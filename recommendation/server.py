"""Single-process interactive LAN preview. No NAS connections or audio files."""
import argparse
import asyncio
from contextlib import closing, nullcontext, suppress
import ctypes
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import secrets
import sqlite3
import ssl
import subprocess
import sys
from urllib.parse import urlsplit

from aiohttp import web

from addon_installer import RESTART_EXIT_CODE, read_json_dict, restore_search
from audio_stage import AudioChunkConflict, AudioQuotaExceeded, AudioStageStore, MAX_AUDIO_CHUNK
from engine import ROOT, validate
from gpu_coord import GpuCoordinator
from ingest import IngestConflictError, IngestStore
from intent import preview
from guided import GuidedTest, MAX_AUDIO
from llm_intent import make_ollama_parser
from credit_review import configure_search_cache, make_credit_reviewer
from more_like_this import MoreLikeThisResolver
from setup_ui import create_setup_app

MAX_QUERY = 128 * 1024
MAX_INGEST = 2 * 1024 * 1024
MUSIC_CONTEXT = (
    "தமிழ் இசை, பாடல்கள், பாடகர், திரைப்படம். Tamil and English music requests. "
    "Ilaiyaraaja, A.R. Rahman, S.P. Balasubrahmanyam, SPB, Yesudas, Janaki, Chitra, "
    "Chinmayi, PBS, MSV, TMS. இளையராஜா, ரஹ்மான், எஸ்.பி.பி, ஜானகி, சித்ரா, டி.எம்.எஸ்."
)
MUSIC_CONTEXT_EN = (
    "Tamil and English music requests in English script. "
    "Ilaiyaraaja, A.R. Rahman, S.P. Balasubrahmanyam, SPB, Yesudas, Janaki, Chitra, "
    "Chinmayi, PBS, MSV, TMS, Anirudh, Yuvan Shankar Raja, Harris Jayaraj, Sai Abhyankar."
)


def transcriber(model_path, device="cpu", music_context=False):
    if device == "cuda" and os.name == "nt":
        import sysconfig
        root = Path(sysconfig.get_path("purelib")) / "nvidia"
        bins = [str(root / lib / "bin") for lib in ("cublas", "cudnn", "cuda_nvrtc")
                if (root / lib / "bin").is_dir()]
        if bins:
            os.environ["PATH"] = os.pathsep.join([*bins, os.environ["PATH"]])
    import numpy as np
    from faster_whisper import WhisperModel

    model = WhisperModel(str(model_path), device=device,
                         compute_type="float16" if device == "cuda" else "int8",
                         cpu_threads=1, num_workers=1, local_files_only=True)
    if not model.model.is_multilingual:
        raise ValueError("Use a multilingual Whisper model")

    def recognize_with_metadata(data, language):
        if not data or len(data) % 2 or len(data) > MAX_AUDIO:
            raise ValueError("Record up to 15 seconds")
        samples = np.frombuffer(data, dtype="<i2").astype(np.float32) / 32768
        if not samples.any():
            return {"transcript": "", "language": language, "language_prob": 0.0, "low_confidence": True}
        active_prompt = (MUSIC_CONTEXT_EN if language == "en" else MUSIC_CONTEXT) if music_context else None
        segments, info = model.transcribe(
            samples,
            language=language,
            beam_size=3,
            initial_prompt=active_prompt,
            condition_on_previous_text=False,
            max_new_tokens=128,
        )
        kept = []
        low_conf = False
        for s in segments:
            no_speech = getattr(s, "no_speech_prob", None)
            avg_logprob = getattr(s, "avg_logprob", None)
            if (
                isinstance(no_speech, (int, float))
                and isinstance(avg_logprob, (int, float))
                and no_speech > 0.85
                and avg_logprob < -1.0
            ):
                low_conf = True
                continue
            if isinstance(avg_logprob, (int, float)) and avg_logprob < -1.1:
                low_conf = True
            txt = s.text.strip()
            if txt:
                kept.append(txt)
        text = " ".join(kept).strip()
        # Whisper sometimes repeats a list from its prompt on uncertain audio.
        if active_prompt and text.count(",") >= 2 and text.rstrip(".") in active_prompt:
            text = ""
            low_conf = True
        detected_lang = getattr(info, "language", None) if info is not None else language
        lang_prob = float(getattr(info, "language_probability", 0.0) or 0.0) if info is not None else 0.0
        return {
            "transcript": text,
            "language": detected_lang or language,
            "language_prob": round(lang_prob, 3),
            "low_confidence": bool(low_conf or not text),
        }

    def recognize(data, language):
        return recognize_with_metadata(data, language)["transcript"]

    recognize.with_metadata = recognize_with_metadata
    return recognize


def _parse_exclude_header(raw_header):
    if not raw_header or not raw_header.strip():
        return []
    text = raw_header.strip()
    if text.startswith("["):
        try:
            items = json.loads(text)
            if isinstance(items, list):
                return [s.strip() for s in items if isinstance(s, str) and s.strip()][:4096]
        except ValueError:
            pass
    return [s.strip() for s in text.split(",") if s.strip()][:4096]


async def _execute_text_or_structured_query(active_snap, body, llm_parser=None, gpu_coord=None):
    used_llm = False
    rule_result = None
    try:
        rule_result = preview(active_snap, body)
    except ValueError:
        if not llm_parser or not isinstance(body, dict) or "text" not in body:
            raise
    # Strict LLM gate: only escalate when deterministic rules failed OR fell through
    # to an unmatched catch-all phrase with >= 3 words. NEVER escalate explicit
    # song_from_film, songs_from_film, exact_title, grounded_entity, or facet parses.
    needs_llm = (
        llm_parser is not None
        and isinstance(body, dict)
        and isinstance(body.get("text"), str)
        and (
            rule_result is None
            or (
                rule_result.get("parse_kind") == "catchall_title"
                and not rule_result["results"]
                and len(body["text"].split()) >= 3
            )
        )
    )
    if needs_llm:
        try:
            if gpu_coord:
                with gpu_coord.interactive_scope("qwen"):
                    structured = await asyncio.to_thread(
                        llm_parser,
                        body["text"],
                        body.get("current"),
                        body.get("exclude"),
                        active_snap,
                    )
            else:
                structured = await asyncio.to_thread(
                    llm_parser,
                    body["text"],
                    body.get("current"),
                    body.get("exclude"),
                    active_snap,
                )
            llm_result = preview(active_snap, structured)
            if rule_result is None or llm_result["results"] or not rule_result["results"]:
                result = llm_result
                used_llm = True
            else:
                result = rule_result
        except Exception as exc:
            print(f"[llm] fallback skipped: {exc}", flush=True)
            if rule_result is None:
                raise
            result = rule_result
    else:
        result = rule_result
    result["parser"] = "ollama" if used_llm else "rules"
    return result


def application(snapshot, origins, digest=None, recognize=None, guided=None,
                ingest_digest=None, store=None, llm_parser=None,
                audio_stage=None, gpu_coord=None, similar_resolver=None, credit_reviewer=None):
    validate(snapshot)
    sessions = {"original": guided}
    memory_feedback = {}
    credit_lock = asyncio.Lock()

    async def serve_credit_review(request):
        headers = {"Cache-Control": "no-store"}
        def reply(status=200, **body):
            return web.json_response(body, status=status, headers=headers)
        auth = request.headers.get("Authorization", "")
        if not ingest_digest or not auth.startswith("Bearer ") or not secrets.compare_digest(
                hashlib.sha256(auth[7:].encode()).hexdigest(), ingest_digest):
            return reply(401, error="Check your Recommendation Engine ingest token")
        if request.content_type != "application/json" or request.content_length is None or request.content_length > 65536:
            return reply(400, error="Invalid credit review request")
        try:
            body = json.loads(await asyncio.wait_for(request.read(), 10))
            rows = body.get("rows") if isinstance(body, dict) else None
            if not isinstance(rows, list) or not 0 < len(rows) <= 64 or any(
                    not isinstance(row, dict) or row.get("index") != i or
                    not isinstance(row.get("title"), str) or not isinstance(row.get("artist"), str)
                    for i, row in enumerate(rows)):
                return reply(400, error="Invalid credit evidence")
            if credit_lock.locked() or (gpu_coord and gpu_coord.interactive_status()["active_kinds"]):
                headers["Retry-After"] = "30"
                return reply(503, error="Recommendation Engine is busy")
            async with credit_lock:
                with gpu_coord.interactive_scope("qwen", ttl_secs=90) if gpu_coord else nullcontext():
                    task = asyncio.create_task(credit_reviewer(body))
                    try:
                        while not task.done():
                            if request.transport is None or request.transport.is_closing():
                                return reply(499, error="Credit review cancelled")
                            await asyncio.wait({task}, timeout=0.25)
                        selected = task.result()
                        if body.get("mode") == "field_research":
                            return reply(**selected) if isinstance(selected, dict) else reply(available=False)
                        if body.get("mode") == "album_alignment":
                            return reply(indices=selected)
                        if body.get("mode") == "film_spellings":
                            if not isinstance(selected, list):
                                return reply(502, error="Invalid film search hints")
                            if hasattr(selected, "searched"):
                                return reply(spellings=selected, searchMatches=selected.search_matches,
                                             searched=selected.searched, pageCount=selected.page_count,
                                             modeled=selected.modeled)
                            return reply(spellings=selected)
                        if selected is not None and (type(selected) is not int or not 0 <= selected < len(rows)):
                            return reply(502, error="Invalid model evidence index")
                        return reply(index=selected)
                    finally:
                        if not task.done():
                            task.cancel()
                            with suppress(asyncio.CancelledError):
                                await task
        except (ValueError, TypeError, TimeoutError):
            return reply(400, error="Invalid credit review request or response")
        except Exception:
            headers["Retry-After"] = "60"
            return reply(503, error="Qwen is unavailable")

    async def serve_audio_chunk(request):
        headers = {"Cache-Control": "no-store"}

        def reply(_status=200, **body):
            return web.json_response(body, status=_status, headers=headers)

        auth = request.headers.get("Authorization", "")
        if not ingest_digest or not auth.startswith("Bearer ") or not secrets.compare_digest(
                hashlib.sha256(auth[7:].encode()).hexdigest(), ingest_digest):
            return reply(401, error="Check your Recommendation Engine ingest token")
        if not audio_stage:
            return reply(503, error="Audio staging disabled")
        if request.content_type != "application/octet-stream":
            return reply(415, error="Unsupported format")
        if request.content_length is None or request.content_length > MAX_AUDIO_CHUNK:
            return reply(413, error="Chunk exceeds 512 KiB limit")
        try:
            data = await asyncio.wait_for(request.read(), 15)
            if len(data) > MAX_AUDIO_CHUNK:
                return reply(413, error="Chunk exceeds 512 KiB limit")
            total_bytes = int(request.headers.get("X-Cadence-Total-Bytes", "-1"))
            offset = int(request.headers.get("X-Cadence-Offset", "-1"))
            is_final = request.headers.get("X-Cadence-Final", "0") == "1"
            res = await asyncio.to_thread(
                audio_stage.ingest_chunk,
                library=request.headers.get("X-Cadence-Library", ""),
                generation=request.headers.get("X-Cadence-Generation", ""),
                track_id=request.headers.get("X-Cadence-Track-Id", ""),
                file_rev=request.headers.get("X-Cadence-File-Rev", ""),
                total_bytes=total_bytes,
                offset=offset,
                chunk=data,
                chunk_sha256=request.headers.get("X-Cadence-Chunk-Sha256", ""),
                is_final=is_final,
                final_sha256=request.headers.get("X-Cadence-Final-Sha256"),
                file_ext=request.headers.get("X-Cadence-File-Ext", "bin"),
            )
            return reply(**res)
        except AudioChunkConflict as exc:
            return reply(
                409,
                error=str(exc),
                action=exc.action,
                acked_offset=exc.acked_offset,
                expected_file_rev=exc.expected_file_rev,
            )
        except AudioQuotaExceeded as exc:
            return reply(507, error=str(exc))
        except (ValueError, TypeError, TimeoutError, web.HTTPRequestEntityTooLarge) as exc:
            message = str(exc) if type(exc) is ValueError else "Check the audio chunk request"
            return reply(400, error=message)
        except Exception:
            return reply(500, error="Audio chunk staging failed")

    async def serve_ingest(request):
        headers = {"Cache-Control": "no-store"}

        def reply(_status=200, **body):
            return web.json_response(body, status=_status, headers=headers)

        auth = request.headers.get("Authorization", "")
        if not ingest_digest or not auth.startswith("Bearer ") or not secrets.compare_digest(
                hashlib.sha256(auth[7:].encode()).hexdigest(), ingest_digest):
            return reply(401, error="Check your Recommendation Engine ingest token")
        if request.content_type != "application/json":
            return reply(415, error="Unsupported format")
        if request.content_length is None or request.content_length > MAX_INGEST:
            return reply(413, error="Request too large")
        try:
            data = await asyncio.wait_for(request.read(), 15)
            body = json.loads(data)
            if request.path == "/v1/catalogue/batches":
                res = store.ingest_catalogue_batch(body)
                if audio_stage and res.get("published"):
                    snap = store.current_snapshot()
                    audio_stage.invalidate_for_catalogue(
                        snap["library"], snap["generation"], [t["id"] for t in snap["tracks"]]
                    )
                return reply(**res)
            if request.path == "/v1/history/batches":
                return reply(**store.ingest_history_batch(body))
            return reply(404, error="Unknown ingest route")
        except IngestConflictError as exc:
            return reply(409, error=str(exc), action="resync_snapshot",
                         committed_revision=exc.committed_revision)
        except (ValueError, TypeError, RecursionError, TimeoutError, web.HTTPRequestEntityTooLarge) as exc:
            message = str(exc) if type(exc) is ValueError else "Check the ingest batch"
            return reply(400, error=message)
        except Exception:
            return reply(500, error="Ingest failed")

    async def serve_audio_needed(request):
        headers = {"Cache-Control": "no-store"}

        def reply(_status=200, **body):
            return web.json_response(body, status=_status, headers=headers)

        auth = request.headers.get("Authorization", "")
        if not ingest_digest or not auth.startswith("Bearer ") or not secrets.compare_digest(
                hashlib.sha256(auth[7:].encode()).hexdigest(), ingest_digest):
            return reply(401, error="Check your Recommendation Engine ingest token")
        if request.content_length and request.content_length > MAX_QUERY:
            return reply(413, error="Request too large")
        try:
            raw = await asyncio.wait_for(request.read(), 10)
            body = json.loads(raw) if raw.strip() else {}
            if not isinstance(body, dict):
                raise ValueError("Expected JSON object")
            snap = store.current_snapshot()
            req_lib = body.get("library")
            req_gen = body.get("generation")
            if (req_lib and req_lib != snap.get("library")) or (
                req_gen and req_gen != snap.get("generation")
            ):
                return reply(
                    409,
                    error="Catalogue library or generation mismatch; resync snapshot",
                    action="resync_snapshot",
                    committed_revision=snap.get("revision"),
                )
            excluded = set()
            if audio_stage:
                for item in audio_stage.list_verified_files(snap.get("library"), snap.get("generation")):
                    excluded.add(item["track_id"])
            try:
                with closing(sqlite3.connect(store.db_path, timeout=30.0)) as conn:
                    lib = snap.get("library") or ""
                    gen = snap.get("generation") or ""
                    try:
                        rows = conn.execute(
                            "SELECT DISTINCT track_id FROM audio_extract_failures "
                            "WHERE error_kind NOT IN ('transient_lock', 'missing_staged_file') "
                            "AND (library = '' OR (library = ? AND generation = ?))",
                            (lib, gen),
                        ).fetchall()
                    except sqlite3.OperationalError:
                        rows = conn.execute(
                            "SELECT DISTINCT track_id FROM audio_extract_failures "
                            "WHERE error_kind NOT IN ('transient_lock', 'missing_staged_file')"
                        ).fetchall()
                    for (tid,) in rows:
                        if tid:
                            excluded.add(tid)
            except sqlite3.Error:
                pass
            if similar_resolver is not None:
                res = await asyncio.to_thread(similar_resolver.missing_tracks, snap, excluded)
            else:
                tracks = snap.get("tracks") or []
                missing_ids = [t["id"] for t in tracks if t["id"] not in excluded]
                res = {
                    "library": snap.get("library"),
                    "generation": snap.get("generation"),
                    "revision": snap.get("revision"),
                    "total_tracks": len(tracks),
                    "covered_count": 0,
                    "missing_count": len(missing_ids),
                    "missing_track_ids": missing_ids,
                }
            return reply(**res)
        except (ValueError, TypeError, TimeoutError, web.HTTPRequestEntityTooLarge) as exc:
            message = str(exc) if type(exc) is ValueError else "Check the audio needed request"
            return reply(400, error=message)
        except Exception:
            return reply(500, error="Audio coverage check failed")

    async def serve(request):
        origin = request.headers.get("Origin")
        if origin not in origins:
            raise web.HTTPForbidden()
        headers = {"Access-Control-Allow-Origin": origin, "Vary": "Origin",
                   "Cache-Control": "no-store"}

        def reply(_status=200, **body):
            return web.json_response(body, status=_status, headers=headers)

        if request.method == "OPTIONS":
            headers.update({"Access-Control-Allow-Methods": "POST",
                            "Access-Control-Allow-Headers": "Authorization, Content-Type, X-Language, X-Current-Track, X-Exclude-Tracks",
                            "Access-Control-Allow-Private-Network": "true"})
            return reply()
        if digest:
            auth = request.headers.get("Authorization", "")
            if not auth.startswith("Bearer ") or not secrets.compare_digest(
                    hashlib.sha256(auth[7:].encode()).hexdigest(), digest):
                return reply(401, error="Check your Recommendation Engine query token")
        if request.path == "/v1/pair":
            active_lib = (store.committed_catalogue_state() or snapshot)["library"] if store else snapshot["library"]
            return reply(library=active_lib, voice=bool(recognize), guided=bool(guided), llm=bool(llm_parser))
        session = guided
        if request.path.startswith("/v1/test"):
            suite = request.query.get("suite", "original")
            if suite not in ("original", "films", "personal"):
                return reply(400, error="Unknown test")
            if suite not in sessions:
                personal = suite == "personal"
                label = "Whisper large-v3 · Personal searches" if personal else "English commands · Tamil film titles"
                sessions[suite] = GuidedTest(guided.folder / suite, label, films=not personal, personal=personal)
            session = sessions[suite]
        if request.path == "/v1/test":
            return reply(**session.status(), filmTest=True, personalTest=True)
        saving = request.path == "/v1/test/save"
        voice_query = request.path == "/v1/voice-query"
        voice = request.path == "/v1/transcribe" or voice_query
        binary = voice or saving
        if request.content_type != ("application/octet-stream" if binary else "application/json"):
            return reply(415, error="Unsupported format")
        if request.content_length is None or request.content_length > (MAX_AUDIO if binary else MAX_QUERY):
            return reply(413, error="Request too large")
        try:
            data = await asyncio.wait_for(request.read(), 10)
            if request.path.startswith("/v1/test/"):
                if request.query.get("version") != session.version:
                    return reply(409, error="Prompts changed. Reopen the test.")
                key = request.query.get("id")
                if saving:
                    session.save(key, data, request.query.get("replace") == "1")
                    return reply(saved=True)
                default_hint = "auto" if session.personal else "en"
                return reply(**session.evaluate(key, recognize, request.query.get("hint", default_hint)))
            if voice and not voice_query:
                if not recognize:
                    return reply(503, error="Voice unavailable. Type your request.")
                language = request.headers.get("X-Language")
                if language not in (None, "ta", "en"):
                    return reply(400, error="Unknown language")
                if gpu_coord:
                    with gpu_coord.interactive_scope("whisper"):
                        transcript = await asyncio.to_thread(recognize, data, language)
                else:
                    transcript = await asyncio.to_thread(recognize, data, language)
                return reply(transcript=transcript)
            if voice_query:
                if not recognize:
                    return reply(503, error="Voice unavailable. Type your request.")
                language = request.headers.get("X-Language")
                if language not in (None, "ta", "en"):
                    return reply(400, error="Unknown language")
                current_track = (request.headers.get("X-Current-Track") or "").strip() or None
                exclude_ids = _parse_exclude_header(request.headers.get("X-Exclude-Tracks"))
                with_meta = getattr(recognize, "with_metadata", None)
                if gpu_coord:
                    with gpu_coord.interactive_scope("whisper"):
                        if with_meta is not None:
                            asr_info = await asyncio.to_thread(with_meta, data, language)
                        else:
                            t_text = await asyncio.to_thread(recognize, data, language)
                            asr_info = {"transcript": t_text, "language": language, "language_prob": 0.0, "low_confidence": not bool(t_text)}
                else:
                    if with_meta is not None:
                        asr_info = await asyncio.to_thread(with_meta, data, language)
                    else:
                        t_text = await asyncio.to_thread(recognize, data, language)
                        asr_info = {"transcript": t_text, "language": language, "language_prob": 0.0, "low_confidence": not bool(t_text)}
                transcript = (asr_info.get("transcript") or "").strip()
                asr_meta = {
                    "language": asr_info.get("language"),
                    "language_prob": asr_info.get("language_prob", 0.0),
                    "low_confidence": bool(asr_info.get("low_confidence", False)),
                }
                if store:
                    active_snap = store.current_snapshot()
                elif memory_feedback:
                    active_snap = dict(
                        snapshot,
                        tracks=[
                            dict(t, favorite=True) if memory_feedback.get(t["id"]) == "favorite"
                            else dict(t, favorite=False) if memory_feedback.get(t["id"]) == "dislike"
                            else t
                            for t in snapshot["tracks"]
                        ],
                    )
                else:
                    active_snap = snapshot
                if not transcript:
                    empty_resp = {
                        "version": active_snap["version"],
                        "library": active_snap["library"],
                        "generation": active_snap["generation"],
                        "revision": active_snap["revision"],
                        "as_of": active_snap["as_of"],
                        "transcript": "",
                        "asr": asr_meta,
                        "action": "play_now",
                        "parse_kind": "empty",
                        "confidence_tier": "low",
                        "confidence_score": 0.0,
                        "parser": "rules",
                        "interpretation": {"mode": "search", "singers": [], "exclude": exclude_ids},
                        "results": [],
                        "other_editions": [],
                        "alternatives": [],
                        "suggestion": "No speech detected. Hold the mic and try again.",
                    }
                    if store:
                        empty_resp["freshness"] = store.freshness()
                    return reply(**empty_resp)
                q_body = {"version": 1, "text": transcript, "exclude": exclude_ids}
                if current_track:
                    q_body["current"] = current_track
                result = await _execute_text_or_structured_query(
                    active_snap, q_body, llm_parser=llm_parser, gpu_coord=gpu_coord
                )
                result["transcript"] = transcript
                result["asr"] = asr_meta
                if store:
                    fresh = store.freshness()
                    result["freshness"] = fresh
                    if (result["interpretation"].get("min_days") or result["interpretation"].get("mode") == "rediscover"):
                        status = fresh["history"]["coverage_status"]
                        if status == "unknown_after_unclean_shutdown":
                            result["notice"] = "History coverage is uncertain after an unclean NAS shutdown. Results are provisional."
                        elif status != "complete":
                            result["notice"] = "Listening history coverage is incomplete. Unobserved tracks are not treated as never played."
                return reply(**result)
            body = json.loads(data)
            if request.path == "/v1/feedback":
                if store:
                    return reply(**store.record_feedback(body))
                if not isinstance(body, dict) or body.get("version") != 1:
                    raise ValueError("Expected a v1 feedback request")
                tid = body.get("track_id")
                pref = str(body.get("preference", "")).strip().lower()
                if not isinstance(tid, str) or not tid.strip() or not any(t["id"] == tid for t in snapshot["tracks"]):
                    raise ValueError("Unknown track_id")
                if pref not in ("favorite", "dislike", "neutral"):
                    raise ValueError("Preference must be favorite, dislike, or neutral")
                if pref == "neutral":
                    memory_feedback.pop(tid, None)
                else:
                    memory_feedback[tid] = pref
                return reply(status="saved", library=snapshot["library"], track_id=tid,
                             preference=pref, reversible=True)
            if store:
                active_snap = store.current_snapshot()
            elif memory_feedback:
                active_snap = dict(
                    snapshot,
                    tracks=[
                        dict(t, favorite=True) if memory_feedback.get(t["id"]) == "favorite"
                        else dict(t, favorite=False) if memory_feedback.get(t["id"]) == "dislike"
                        else t
                        for t in snapshot["tracks"]
                    ],
                )
            else:
                active_snap = snapshot
            if (
                similar_resolver is not None
                and isinstance(body, dict)
                and "text" not in body
                and body.get("mode") == "similar"
            ):
                result = similar_resolver.preview_similar(active_snap, body)
                result["parser"] = "structured"
                if store:
                    result["freshness"] = store.freshness()
                return reply(**result)
            result = await _execute_text_or_structured_query(
                active_snap, body, llm_parser=llm_parser, gpu_coord=gpu_coord
            )
            if store:
                fresh = store.freshness()
                result["freshness"] = fresh
                if (result["interpretation"].get("min_days") or result["interpretation"].get("mode") == "rediscover"):
                    status = fresh["history"]["coverage_status"]
                    if status == "unknown_after_unclean_shutdown":
                        result["notice"] = "History coverage is uncertain after an unclean NAS shutdown. Results are provisional."
                    elif status != "complete":
                        result["notice"] = "Listening history coverage is incomplete. Unobserved tracks are not treated as never played."
            return reply(**result)
        except (ValueError, TypeError, RecursionError, TimeoutError, web.HTTPRequestEntityTooLarge) as exc:
            message = str(exc) if type(exc) is ValueError and not voice else "Check the request"
            return reply(400, error=message)
        except Exception:
            return reply(500, error="Request failed. Try typing instead.")

    app = web.Application(client_max_size=max(MAX_AUDIO, MAX_INGEST) + 1, handler_args={"auto_decompress": False})
    routes = ["/v1/pair", "/v1/query", "/v1/transcribe", "/v1/voice-query", "/v1/feedback"]
    if guided:
        routes.extend(["/v1/test", "/v1/test/save", "/v1/test/score"])
    for path in routes:
        app.router.add_options(path, serve)
        app.router.add_post(path, serve)
    if ingest_digest and store:
        for path in ("/v1/catalogue/batches", "/v1/history/batches"):
            app.router.add_post(path, serve_ingest)
        app.router.add_post("/v1/audio/needed", serve_audio_needed)
    if ingest_digest and audio_stage:
        app.router.add_post("/v1/audio/chunks", serve_audio_chunk)
    if ingest_digest and credit_reviewer:
        app.router.add_post("/v1/enrichment/credit-review", serve_credit_review)
    return app


def isolate(mask):
    if mask < 4 or mask & 3:
        raise ValueError("Reserve CPUs 0 and 1 and omit the streaming core")
    if os.name == "nt":
        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        process = ctypes.c_void_p(-1)
        if not (kernel.SetProcessAffinityMask(process, ctypes.c_size_t(mask))
                and kernel.SetPriorityClass(process, 0x4000)  # BELOW_NORMAL_PRIORITY_CLASS
                and kernel.SetThreadPriority(ctypes.c_void_p(-2), 0x10000)):  # THREAD_MODE_BACKGROUND_BEGIN
            raise ctypes.WinError(ctypes.get_last_error())
    elif sys.platform.startswith("linux"):
        cpus = {cpu for cpu in range(mask.bit_length()) if mask & (1 << cpu)}
        allowed = os.sched_getaffinity(0)
        if not cpus.issubset(allowed):
            raise ValueError("CPU affinity mask includes CPUs unavailable to this process")
        os.sched_setaffinity(0, cpus)
        os.nice(10)
    for var in ("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS", "MKL_NUM_THREADS"):
        os.environ[var] = "1"
    os.environ["HF_HUB_OFFLINE"] = "1"


def _serve_with_optional_setup(app, host, port, tls, setup_app=None, setup_port=0, restart_event=None):
    if setup_app is None or setup_port <= 0:
        web.run_app(app, host=host, port=port, ssl_context=tls, access_log=None)
        return False

    async def _run():
        main_runner = web.AppRunner(app, access_log=None)
        setup_runner = web.AppRunner(setup_app, access_log=None)
        await main_runner.setup()
        await setup_runner.setup()
        try:
            main_site = web.TCPSite(main_runner, host=host, port=port, ssl_context=tls)
            setup_site = web.TCPSite(setup_runner, host="127.0.0.1", port=setup_port)
            await main_site.start()
            await setup_site.start()
            print(f"[server] HTTPS listening on https://{host}:{port}", flush=True)
            print(f"[server] Setup UI listening on http://127.0.0.1:{setup_port}/", flush=True)
            while not (restart_event is not None and restart_event.is_set()):
                await asyncio.sleep(0.25)
            return True
        finally:
            await setup_runner.cleanup()
            await main_runner.cleanup()

    try:
        return bool(asyncio.run(_run()))
    except KeyboardInterrupt:
        return False


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--issue", choices=["query", "ingest"])
    parser.add_argument("--data-dir", type=Path)
    parser.add_argument("--config", type=Path)
    parser.add_argument("--host")
    parser.add_argument("--port", type=int)
    parser.add_argument("--setup-port", type=int, default=0)
    parser.add_argument("--origin", action="append")
    parser.add_argument("--cert", type=Path)
    parser.add_argument("--key", type=Path)
    parser.add_argument("--model", type=Path)
    parser.add_argument("--device", choices=("cpu", "cuda"))
    parser.add_argument("--music-context", action="store_true")
    parser.add_argument("--voice-test-dir", type=Path)
    parser.add_argument("--snapshot", type=Path, default=ROOT / "fixture.json")
    parser.add_argument("--store", type=Path)
    parser.add_argument("--audio-stage-dir", type=Path)
    parser.add_argument("--audio-stage-quota-mib", type=int)
    parser.add_argument("--no-audio-worker", action="store_true")
    parser.add_argument("--llm-model", type=str)
    parser.add_argument("--llm-url", type=str)
    parser.add_argument("--audio-index", type=Path)
    parser.add_argument("--ready-manifest", type=Path)
    parser.add_argument("--require-query-key", action="store_true")
    parser.add_argument("--mask", type=lambda s: int(s, 0))
    args = parser.parse_args()

    data_dir = args.data_dir.resolve() if args.data_dir else ROOT
    config_path = args.config.resolve() if args.config else (data_dir / "config.json" if args.data_dir else None)
    cfg = read_json_dict(config_path) if config_path else {}
    if config_path:
        restore_search(data_dir, config_path, cfg)

    if cfg.get("deployment_mode", "separate_host") != "separate_host":
        parser.error("Co-located recommendation hosting is not supported: playback isolation is not yet available")

    if args.issue:
        token = secrets.token_urlsafe(32)
        data_dir.mkdir(parents=True, exist_ok=True)
        (data_dir / (args.issue + ".key")).write_text(hashlib.sha256(token.encode()).hexdigest())
        print(token)
        return

    bind_host = args.host or cfg.get("host") or "127.0.0.1"
    bind_port = args.port or int(cfg.get("port") or 8443)
    origins = args.origin or cfg.get("origins") or []
    cert_path = args.cert or (Path(cfg["cert"]) if cfg.get("cert") else (data_dir / "certs" / "server.pem" if args.data_dir else None))
    key_path = args.key or (Path(cfg["key"]) if cfg.get("key") else (data_dir / "certs" / "server.key" if args.data_dir else None))
    raw_mask = args.mask if args.mask is not None else cfg.get("mask")
    mask = int(str(raw_mask), 0) if raw_mask is not None else None
    model_path = args.model or (Path(cfg["model"]) if cfg.get("model") else None)
    device = args.device or cfg.get("device") or "cpu"
    music_context = bool(args.music_context or cfg.get("music_context", False))
    llm_model = args.llm_model or cfg.get("llm_model") or None
    llm_url = args.llm_url or cfg.get("llm_url") or "http://127.0.0.1:11434"
    quota_mib = args.audio_stage_quota_mib if args.audio_stage_quota_mib is not None else int(cfg.get("audio_stage_quota_mib") or 4096)
    require_query_key = bool(args.require_query_key or cfg.get("require_query_key", False))
    audio_worker_enabled = (not args.no_audio_worker) and bool(cfg.get("audio_worker_enabled", not bool(args.data_dir)))

    if not all((mask, cert_path, key_path, origins)):
        parser.error("Specify --mask, --cert, --key and at least one --origin (or provide them in --config)")
    host = ipaddress.IPv4Address(bind_host)
    if not any(host in ipaddress.ip_network(net) for net in
               ("127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")):
        parser.error("Bind to loopback or a private IPv4 address")
    for origin in origins:
        url = urlsplit(origin)
        local_http = url.scheme == "http" and url.hostname in ("localhost", "127.0.0.1", "tauri.localhost")
        if not url.hostname or url.username or (origin != "https://" + url.netloc and not (local_http and origin == "http://" + url.netloc)):
            parser.error("Supply an exact HTTPS origin (or local Tauri/localhost origin)")
    isolate(mask)
    data_dir.mkdir(parents=True, exist_ok=True)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert_path, key_path)
    snapshot = json.loads(args.snapshot.read_text("utf8"))
    guided = None
    if args.voice_test_dir:
        if not model_path or device != "cuda" or not music_context:
            parser.error("Guided tests require --model, --device cuda and --music-context")
        if "models--Systran--faster-whisper-large-v3" not in model_path.resolve().parts and "whisper-large-v3" not in model_path.resolve().parts:
            parser.error("Use the cached Systran Whisper large-v3 snapshot")
        guided = GuidedTest(args.voice_test_dir, "Whisper large-v3 · CUDA FP16 · Tamil hint for mixed speech")
        token = secrets.token_hex(8)
        digest = hashlib.sha256(token.encode()).hexdigest()
        print("Temporary voice test token (expires on stop):", token, flush=True)
    else:
        qkey_path = data_dir / "query.key"
        if require_query_key and not qkey_path.is_file():
            parser.error("Query authentication is enabled but query.key is missing")
        digest = qkey_path.read_text().strip() if (require_query_key and qkey_path.is_file()) else None
        if require_query_key and (len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest)):
            parser.error("Query authentication is enabled but query.key is invalid")
    ingest_key_path = data_dir / "ingest.key"
    ingest_digest = ingest_key_path.read_text().strip() if ingest_key_path.is_file() else None
    store = None
    audio_stage = None
    gpu_coord = None
    db_path = args.store or (data_dir / "ingest.sqlite3")
    stage_dir = args.audio_stage_dir or (data_dir / "audio_staging")
    if args.store or ingest_digest or args.data_dir:
        store = IngestStore(db_path, initial_snapshot=snapshot)
        gpu_coord = GpuCoordinator(db_path)
    if args.audio_stage_dir or ingest_digest or args.data_dir:
        audio_stage = AudioStageStore(
            db_path,
            stage_dir,
            quota_bytes=quota_mib * 1024 * 1024,
        )
    if args.data_dir and cfg.get("searxng"):
        try:
            configure_search_cache(data_dir / "searxng_cache.sqlite3")
        except (sqlite3.Error, OSError):
            configure_search_cache(None)
            print("Search cache unavailable, using memory only", flush=True)
    llm_parser = make_ollama_parser(llm_model, llm_url) if llm_model else None
    credit_reviewer = make_credit_reviewer(llm_model, llm_url, bool(cfg.get("searxng")))
    index_path = args.audio_index or (data_dir / "audio_index.sqlite3")
    default_collection = (data_dir / "collection") if args.data_dir else (ROOT / "tamil_collection")
    ready_path = args.ready_manifest or (default_collection / "ready.json")
    durations_path = ROOT / "listening_sets" / "2" / "durations.json"
    similar_resolver = MoreLikeThisResolver(
        index_path=index_path if index_path.is_file() else None,
        ready_path=ready_path if ready_path.is_file() else None,
        durations_path=durations_path if durations_path.is_file() else None,
    )
    rec = None
    if model_path:
        try:
            rec = transcriber(model_path, device, music_context)
        except Exception as exc:
            if args.data_dir:
                print(f"[server] warning: voice model disabled ({exc})", flush=True)
            else:
                raise
    app = application(snapshot, origins, digest,
                      rec,
                      guided, ingest_digest=ingest_digest, store=store, llm_parser=llm_parser,
                      audio_stage=audio_stage, gpu_coord=gpu_coord,
                      similar_resolver=similar_resolver, credit_reviewer=credit_reviewer)
    if audio_stage is not None and audio_worker_enabled:
        worker_cmd = [
            sys.executable,
            "-u",
            str(ROOT / "audio_worker.py"),
            "--db",
            str(db_path),
            "--stage-dir",
            str(stage_dir),
            "--collection",
            str(ready_path.parent),
            "--essentia-script",
            str(ROOT / "essentia_pilot.py"),
            "--audio-index",
            str(index_path),
            "--mask",
            hex(mask),
            "--device",
            cfg.get("acoustic_device", "cuda"),
        ]
        worker_env = os.environ.copy()
        hf_cache_dir = data_dir / "models" / "hf_cache"
        if not worker_env.get("HF_HOME") and (hf_cache_dir.is_dir() or args.data_dir):
            hf_cache_dir.mkdir(parents=True, exist_ok=True)
            worker_env["HF_HOME"] = str(hf_cache_dir)
        worker_proc = subprocess.Popen(worker_cmd, cwd=ROOT, env=worker_env)
        print(f"[server] started audio_worker.py (pid={worker_proc.pid})", flush=True)

        async def _stop_audio_worker(_app):
            if worker_proc.poll() is None:
                worker_proc.terminate()
                try:
                    await asyncio.to_thread(worker_proc.wait, 5)
                except subprocess.TimeoutExpired:
                    worker_proc.kill()

        app.on_cleanup.append(_stop_audio_worker)

    setup_app = None
    restart_event = None
    if args.setup_port and args.setup_port > 0:
        import threading
        restart_event = threading.Event()
        setup_app = create_setup_app(
            data_dir=data_dir,
            config_path=config_path or (data_dir / "config.json"),
            cert_path=cert_path,
            engine_url=f"https://{bind_host}:{bind_port}",
            on_restart=restart_event.set,
        )

    should_restart = _serve_with_optional_setup(
        app,
        host=bind_host,
        port=bind_port,
        tls=tls,
        setup_app=setup_app,
        setup_port=args.setup_port,
        restart_event=restart_event,
    )
    if should_restart:
        sys.exit(RESTART_EXIT_CODE)


if __name__ == "__main__":
    main()

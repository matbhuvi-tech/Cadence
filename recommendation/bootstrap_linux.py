"""Initialize a headless recommendation service from a trusted local console."""
import argparse
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import secrets
import subprocess
from urllib.parse import urlsplit


def initialize(data_dir: Path, host: str, mask: int, origins: list[str]):
    ip = ipaddress.IPv4Address(host)
    allowed = ("127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")
    if not any(ip in ipaddress.ip_network(network) for network in allowed):
        raise ValueError("Host must be a private or loopback IPv4 address")
    if mask < 4 or mask & 3:
        raise ValueError("CPU mask must reserve CPUs 0 and 1")
    if not origins:
        raise ValueError("At least one client origin is required")
    for origin in origins:
        url = urlsplit(origin)
        local_http = url.scheme == "http" and url.hostname in ("localhost", "127.0.0.1", "tauri.localhost")
        if not url.hostname or url.username or (origin != "https://" + url.netloc and not (local_http and origin == "http://" + url.netloc)):
            raise ValueError("Each origin must be an exact HTTPS origin or local Tauri/localhost origin")
    data_dir.mkdir(parents=True, exist_ok=True, mode=0o700)
    cert_dir = data_dir / "certs"
    cert_dir.mkdir(mode=0o700, exist_ok=True)
    targets = [data_dir / "config.json", data_dir / "ingest.key", data_dir / "query.key",
               cert_dir / "server.pem", cert_dir / "server.key"]
    if any(path.exists() for path in targets):
        raise FileExistsError("Configuration already exists; bootstrap does not overwrite it")
    os.chmod(data_dir, 0o700)
    query_token, ingest_token = secrets.token_urlsafe(32), secrets.token_urlsafe(32)
    subprocess.run([
        "openssl", "req", "-x509", "-newkey", "rsa:3072", "-nodes", "-days", "365",
        "-subj", "/CN=Cadence Recommendation Engine", "-addext", f"subjectAltName=IP:{ip}",
        "-keyout", str(targets[4]), "-out", str(targets[3]),
    ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    os.chmod(targets[4], 0o600)
    for path, token in ((targets[1], ingest_token), (targets[2], query_token)):
        path.write_text(hashlib.sha256(token.encode()).hexdigest(), encoding="ascii")
        os.chmod(path, 0o600)
    config = {"host": host, "port": 8443, "mask": mask, "origins": origins,
              "deployment_mode": "separate_host",
              "device": "cpu", "require_query_key": True, "audio_worker_enabled": False}
    targets[0].write_text(json.dumps(config, indent=2) + "\n", encoding="utf8")
    os.chmod(targets[0], 0o600)
    return query_token, ingest_token


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data-dir", type=Path, required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--mask", type=lambda value: int(value, 0), required=True)
    parser.add_argument("--origin", action="append", required=True)
    args = parser.parse_args()
    query, ingest = initialize(args.data_dir, args.host, args.mask, args.origin)
    print("Query token (save securely):", query)
    print("Ingest token (save securely):", ingest)


if __name__ == "__main__":
    main()

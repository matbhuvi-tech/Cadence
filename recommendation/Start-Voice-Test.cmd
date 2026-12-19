@echo off
setlocal
cd /d "%~dp0"
set "TEST_HOME=%USERPROFILE%\.cadence\voice-test"
set "MODEL=%USERPROFILE%\.cache\huggingface\hub\models--Systran--faster-whisper-large-v3\snapshots\edaa852ec7e145841d8ffdb056a99866b5f0a478"
if not defined CADENCE_REC_HOST set "CADENCE_REC_HOST=192.168.1.50"
if not defined CADENCE_CORE_ORIGIN set "CADENCE_CORE_ORIGIN=https://192.168.1.10:4040"
echo Cadence Voice Test - keep this window open. Press Ctrl+C to stop.
echo Save location: %TEST_HOME%\clips
".venv\Scripts\python.exe" -u server.py --host %CADENCE_REC_HOST% --mask 0xf0 --origin https://localhost --origin %CADENCE_CORE_ORIGIN% --origin http://tauri.localhost --origin https://tauri.localhost --origin http://localhost:5173 --cert "%TEST_HOME%\server.pem" --key "%TEST_HOME%\server.key" --model "%MODEL%" --device cuda --music-context --voice-test-dir "%TEST_HOME%\clips"
if errorlevel 1 pause

@echo off
setlocal
cd /d "%~dp0"
set "TEST_HOME=%USERPROFILE%\.cadence\voice-test"
set "MODEL=%USERPROFILE%\.cache\huggingface\hub\models--Systran--faster-whisper-large-v3\snapshots\edaa852ec7e145841d8ffdb056a99866b5f0a478"
echo Cadence Voice Test - keep this window open. Press Ctrl+C to stop.
echo Save location: %TEST_HOME%\clips
".venv\Scripts\python.exe" -u server.py --host 192.168.1.120 --mask 0xf0 --origin https://localhost --origin https://192.168.1.6:4040 --origin http://tauri.localhost --origin https://tauri.localhost --origin http://localhost:5173 --cert "%TEST_HOME%\server.pem" --key "%TEST_HOME%\server.key" --model "%MODEL%" --device cuda --music-context --voice-test-dir "%TEST_HOME%\clips"
if errorlevel 1 pause

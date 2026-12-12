@echo off
setlocal
cd /d "%~dp0"
where pythonw.exe >nul 2>nul
if not errorlevel 1 (
    start "" pythonw.exe "%~dp0app.py"
    exit /b
)
where py.exe >nul 2>nul
if not errorlevel 1 (
    py.exe -3 "%~dp0app.py"
) else (
    python.exe "%~dp0app.py"
)
if errorlevel 1 pause

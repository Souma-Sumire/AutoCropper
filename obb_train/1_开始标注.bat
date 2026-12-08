@echo off
cd /d "%~dp0.."
".venv_obb\Scripts\python.exe" "obb_train\annotator.py"
pause

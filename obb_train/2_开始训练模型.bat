@echo off
cd /d "%~dp0.."
".venv_obb\Scripts\python.exe" "obb_train\prepare_and_train.py"
pause

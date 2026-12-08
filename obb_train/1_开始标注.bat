@echo off
chcp 65001 >nul
cd /d "%~dp0.."
echo 正在启动照片框选标注工具，请勿关闭本窗口...
".venv_obb\Scripts\python.exe" "obb_train\annotator.py"
pause

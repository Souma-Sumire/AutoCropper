@echo off
chcp 65001 >nul
cd /d "%~dp0.."
echo 正在准备数据集并启动模型训练，训练期间请勿关闭本窗口...
".venv_obb\Scripts\python.exe" "obb_train\prepare_and_train.py"
echo.
echo 任务结束，按任意键关闭窗口。
pause >nul

# AutoCropper 项目规范

## 桌面端构建

- 修改 `templates/`、`static/` 或 `desktop/src/` 下的任何代码后，必须在提交与结束回复前执行 `pwsh -NoProfile -File "desktop/build_desktop.ps1"` 重新构建发布包 `dist/AutoCropper/AutoCropper.exe`。

## 框选与自动转正边界

- 编辑期由 OBB 模型自动框选，并在预览阶段通过 `orientation_v2.onnx` 提前预测每张切片的朝向供底部预览条展示，不自动翻转画布大图。
- 导出期由 `orientation_v2.onnx` 统一自动转正输出；界面不添加手动旋转按钮，也不绑定 `Z`/`X`/`C` 旋转快捷键。

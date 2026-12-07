# AutoCropper

面向相册扫描件与多图拼接扫描件的纯 Rust 原生独立桌面批量分图工具（Windows `.exe`），无需浏览器与 Python 运行环境，双击即开。

## 核心能力

- 独立原生桌面窗口（内置 WebView2），前端工作台编译内嵌进可执行文件，全程内存处理无临时目录落盘。
- 自适应扫描盖板背景峰建模、YCbCr 色度前景融合与双阈值核心间隙拆粘连，完整保留高亮天空与泛黄白边。
- 接入 4 分类朝向 ONNX 模型（`models/orientation_v2.onnx`），优先使用 Windows DirectML GPU 批推理加速（兼容 NVIDIA / AMD / Intel 显卡）。
- 全多核并发旋转纠偏、无损近零角度快速切片及批量本地/ZIP 导出。

## 构建与运行

1. 将朝向模型 `orientation_v2.onnx` 放入 `models/` 目录（下载与 OBB 扩展训练规范见 `OBB_TRAINING_GUIDE.md`）。
2. 执行构建打包脚本：

```powershell
pwsh -NoProfile -File desktop/build_desktop.ps1
```

3. 双击运行 `dist/AutoCropper/AutoCropper.exe`。

## 测试与批测

```powershell
cargo test --manifest-path desktop/Cargo.toml
dist/AutoCropper/AutoCropper.exe --bench <扫描图目录>
```

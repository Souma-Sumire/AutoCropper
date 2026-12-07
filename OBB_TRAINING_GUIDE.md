# 相册扫描多图旋转框检测（OBB）模型训练与接入规范

本文档定义 AutoCropper 专属旋转框检测模型（`models/photo_obb.onnx`）的数据合成、训练、导出契约与验收标准，供后续训练任务直接执行。训练完成并将 ONNX 放入指定路径后，桌面端（Rust + DirectML GPU）与 Python 端可直接加载推理。

## 目标与必须解决的困难场景

传统阈值分割在以下场景存在物理上限，OBB 模型必须专门覆盖并彻底解决：

- **无缝隙砖墙拼贴**：多张老照片紧贴摆放、白边互相连通，无可见背景缝隙，且上下错位不存在全局直通切线。
- **高密度小寸照粘连**：单页 15~25 张大小不一的黑白/彩色照片紧凑排列，局部 2~4 张零缝隙紧贴。
- **高亮天空与白边裁切**：照片顶部/边缘存在大面积接近扫描盖板亮度的天空、白墙或泛黄锯齿白边，禁止切裂或漏包白边。
- **低对比度泛黄老照片**：整张照片偏白发灰，与 `225~245` 亮度扫描盖板反差极弱。
- **任意倾斜角**：单张照片相对页面倾斜 `-45° ~ +45°`，要求旋转框紧密贴合四条物理纸边，不做强制横竖转换。

## 模型选型与输入输出契约

- **基座模型**：Ultralytics `yolo11n-obb.pt`（单类别 `0: photo`），兼顾小体积（约 6 MB）与 DirectML GPU 毫秒级推理。
- **输入分辨率**：固定 `1024 x 1024`（`imgsz=1024`），保留紧凑排版的细微纸边特征。
- **输入张量**：名称 `images`，形状 `[1, 3, 1024, 1024]`，`float32`，RGB 通道顺序，像素值归一化到 `[0.0, 1.0]`，等比 letterbox 缩放，空白边缘填充 `114`。
- **输出张量**：标准 Ultralytics OBB 输出，形状 `[1, 6, 21504]`（对应 `cx, cy, w, h, conf, angle_rad`），经 Rotated NMS 过滤后按 letterbox 比例映射回原图坐标。
- **导出路径**：`models/photo_obb.onnx`（已被 `.gitignore` 忽略，打包脚本会将其同步至 `dist/AutoCropper/models/`）。

## 零人工标注合成数据生成规范

无需人工标图，编写脚本自动合成 `8,000 ~ 12,000` 张训练集与 `1,000` 张验证集扫描页（分辨率 `1200 x 1600` 或直接按 `1024` 比例生成）：

1. **底板多样化**：
   - 60% 均匀浅灰/纯白扫描盖板（亮度 `224~252`，叠加 `std=1~5` 高斯纸纹噪点与弱边角渐变阴影）。
   - 25% 泛黄旧相册底纸（带轻微纹理、中缝竖影、折痕）。
   - 15% 深色底板或杂色桌面（提升泛化能力）。
2. **单张子图增强**（素材可取自开源自然照片集 + 随机转黑白/泛黄老照片滤镜）：
   - 70% 添加白边或泛黄边（宽 `2%~8%`），其中 30% 边缘做锯齿/花边裁剪。
   - 40% 在照片顶部或单侧合成高亮过曝天空/亮云渐变（亮度 `205~240`，故意贴近盖板亮度）。
   - 20% 做低对比度褪色处理，模拟发白老照片。
   - 随机添加纸张轻微折痕、划痕与 JPEG 压缩伪影。
3. **排版分布（关键）**：
   - **30% 规整网格**（2x2 到 4x4，正常间距，轻微随机旋转 `±4°`）。
   - **30% 无缝砖墙拼贴**（4~10 张照片边贴边零缝隙摆放，上下错位，交界处可叠加 `1~2px` 微弱纸边阴影线）。
   - **25% 高密度混合小照**（12~25 张不同尺寸照片紧凑混排，局部允许 2~4 张贴边，部分倾斜 `±15°`）。
   - **15% 自由散落大倾角**（3~8 张照片任意旋转 `±45°`，允许轻微局部重叠）。
4. **标注格式**：严格按 Ultralytics OBB 四顶点归一化格式生成 `.txt` 标签：`0 x1 y1 x2 y2 x3 y3 x4 y4`（顶点顺时针或逆时针闭合，覆盖包含白边在内的完整照片物理边界）。

## 训练与 ONNX 导出命令

建议在 CUDA GPU 环境下使用 Ultralytics 训练（RTX 2070 SUPER 8GB 约 20~40 分钟完成）：

```bash
pip install ultralytics onnx onnxslim
```

```python
from ultralytics import YOLO

model = YOLO("yolo11n-obb.pt")
model.train(
    data="dataset_obb.yaml",
    epochs=80,
    imgsz=1024,
    batch=8,
    device=0,
    degrees=15.0,
    mosaic=0.5,
    mixup=0.0,
    hsv_s=0.5,
    hsv_v=0.4,
    close_mosaic=15,
    project="runs/obb",
    name="photo_obb_v1",
)

best = YOLO("runs/obb/photo_obb_v1/weights/best.pt")
best.export(
    format="onnx",
    imgsz=1024,
    opset=17,
    simplify=True,
    dynamic=False,
)
```

导出后将 `best.onnx` 重命名复制到 `models/photo_obb.onnx`。

## GPU 推理运行依赖（Windows DirectML）

桌面端已默认优先启用 Windows DirectML GPU 加速（兼容 NVIDIA / AMD / Intel 显卡，无需安装 CUDA Toolkit）。打包或运行时需确保 `AutoCropper.exe` 同级目录放置 **DirectML 版** `onnxruntime.dll`（可通过 `pip install onnxruntime-directml` 从 `site-packages/onnxruntime/capi/onnxruntime.dll` 获取，体积约 16 MB）。

## 验收门槛

- 验证集 `mAP50 >= 0.98`，`mAP50-95 >= 0.90`。
- 在无缝砖墙拼贴与高密度小照真实扫描图上：照片检出召回率 `>= 98%`，零跨图误粘连、零高亮天空切裂、重叠框对为 `0`。
- DirectML GPU 单页 `1024x1024` 推理耗时 `< 25 ms`。

import numpy as np
import cv2
import pytest
from cropper import ImageCropper

def test_resize_to_limit():
    # 模拟一个 1000x800 的大图
    img = np.zeros((1000, 800, 3), dtype=np.uint8)
    resized, scale = ImageCropper.resize_to_limit(img, max_height=600)
    assert resized.shape[0] == 600
    assert resized.shape[1] == 480
    assert abs(scale - 0.6) < 1e-5

def test_detect_rects_light_bg():
    # 创建 100x100 的白底图 (255)
    img = np.ones((100, 100), dtype=np.uint8) * 255
    # 在 x=20, y=20 处放置一个 30x30 的黑色矩形 (模拟照片)
    img[20:50, 20:50] = 0
    
    # 模糊并二值化
    blurred, thresh = ImageCropper.process_preview(img, 3, 127, "light")
    # 寻轮廓 (最小面积 1%，最大 80%)
    rects, filtered = ImageCropper.detect_rects(thresh, 1.0, 80.0, 0)
    
    assert len(rects) == 1
    assert abs(rects[0]['x'] - 20) <= 2
    assert abs(rects[0]['y'] - 20) <= 2
    assert abs(rects[0]['w'] - 30) <= 2
    assert abs(rects[0]['h'] - 30) <= 2

def test_extract_crop_axis_aligned():
    img = np.zeros((100, 100, 3), dtype=np.uint8)
    img[10:40, 20:50] = (0, 0, 255)
    rect = {"x": 20, "y": 10, "w": 30, "h": 30}
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=False)
    assert crop is not None
    assert crop.shape[0] == 30 and crop.shape[1] == 30

def test_extract_crop_rotated_outputs_target_size():
    img = np.ones((200, 200, 3), dtype=np.uint8) * 255
    img[60:140, 70:150] = (0, 128, 255)
    rect = {
        "x": 70, "y": 60, "w": 80, "h": 80,
        "rotated": {"cx": 110.0, "cy": 100.0, "w": 80.0, "h": 60.0, "angle": 15.0, "points": []}
    }
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=True, bg_type="light")
    assert crop is not None
    # w>=h 时输出约为 80x60
    assert crop.shape[1] == 80
    assert crop.shape[0] == 60

def test_extract_crop_flip180():
    img = np.zeros((40, 60, 3), dtype=np.uint8)
    img[0, 0] = (0, 0, 255)  # 左上角红点
    rect = {"x": 0, "y": 0, "w": 60, "h": 40, "flip180": True}
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=False)
    assert crop is not None
    assert tuple(crop[0, 0]) == (0, 0, 0)
    assert tuple(crop[-1, -1]) == (0, 0, 255)

def test_extract_crop_orient_90_cw():
    img = np.zeros((40, 60, 3), dtype=np.uint8)
    img[0, 0] = (0, 0, 255)  # 左上角红点
    rect = {"x": 0, "y": 0, "w": 60, "h": 40, "orient": 90}
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=False)
    assert crop is not None
    assert crop.shape[0] == 60 and crop.shape[1] == 40
    # 顺时针 90° 后原左上角落到右上角
    assert tuple(crop[0, -1]) == (0, 0, 255)

def test_imwrite_unicode_path(tmp_path):
    img = np.zeros((8, 8, 3), dtype=np.uint8)
    img[:] = (10, 20, 30)
    out = tmp_path / "未标题-1" / "crop_01.png"
    assert ImageCropper.imwrite(str(out), img)
    assert out.exists()
    assert out.stat().st_size > 0

def test_detect_rects_with_hollow_or_scalloped_border():
    # 模拟 200x200 图像中有一个 40x40 空心方框（边缘像素少，但外接矩形占 4%）
    thresh = np.zeros((200, 200), dtype=np.uint8)
    cv2.rectangle(thresh, (50, 50), (90, 90), 255, 2) # 空心矩形框线
    rects, _ = ImageCropper.detect_rects(thresh, min_area_pct=2.0, max_area_pct=80.0, padding=0)
    assert len(rects) == 1
    assert abs(rects[0]['w'] - 41) <= 2
    assert abs(rects[0]['h'] - 41) <= 2

def test_detect_rects_filters_extreme_aspect_ratio():
    # 模拟 200x200 图像中的扫描边缘长条阴影 (180x3, 长宽比 60:1)
    thresh = np.zeros((200, 200), dtype=np.uint8)
    thresh[0:3, 10:190] = 255
    rects, filtered = ImageCropper.detect_rects(thresh, min_area_pct=0.5, max_area_pct=80.0, padding=0)
    assert len(rects) == 0
    assert filtered == 1

def test_imread_unicode_path(tmp_path):
    img = np.full((16, 16, 3), 128, dtype=np.uint8)
    img_path = tmp_path / "中文测试目录_2026" / "测试图片.jpg"
    assert ImageCropper.imwrite(str(img_path), img)
    
    loaded = ImageCropper.imread(str(img_path))
    assert loaded is not None
    assert loaded.shape == (16, 16, 3)

    # 不存在的文件返回 None 而非抛错
    assert ImageCropper.imread(str(tmp_path / "not_exist.jpg")) is None

def test_format_crop_name():
    name = ImageCropper.format_crop_name("{original}_{index:02d}", "scan01.png", 3)
    assert name == "scan01_03.jpg"

    name3 = ImageCropper.format_crop_name("{original}_{index:03d}", "photo.png", 7, ext="png")
    assert name3 == "photo_007.png"


def test_otsu_color_fusion_preserves_light_sky():
    # 白底 (245) 上放置一张顶部为浅蓝天空 (BGR=242,222,200，灰度约 222) 的照片
    bgr = np.full((300, 300, 3), 245, dtype=np.uint8)
    bgr[60:220, 60:200] = (120, 100, 90)
    bgr[60:110, 60:200] = (242, 222, 200)
    gray = cv2.cvtColor(bgr, cv2.COLOR_BGR2GRAY)

    _, mask = ImageCropper.process_preview(
        gray, 3, 200, "light", threshold_mode="otsu", image_bgr=bgr
    )
    rects, _ = ImageCropper.detect_rects(mask, min_area_pct=1.0, max_area_pct=80.0, padding=0)
    assert len(rects) == 1
    # 浅蓝天空被完整保留，高度应接近 160（而非被切掉后只剩 110）
    assert rects[0]["h"] >= 145
    assert rects[0]["y"] <= 68


def test_detect_rects_reading_order_row_clustering():
    # 同一排两张照片上下错位 25px（> 10px），应按从左到右顺序排列
    thresh = np.zeros((300, 400), dtype=np.uint8)
    thresh[65:165, 30:130] = 255    # 左图（稍低 25px）
    thresh[40:140, 220:320] = 255   # 右图（稍高）
    rects, _ = ImageCropper.detect_rects(thresh, min_area_pct=1.0, max_area_pct=80.0, padding=0)
    assert len(rects) == 2
    assert rects[0]["x"] < rects[1]["x"]


def test_suppress_contained_rects():
    rects = [
        {"x": 10, "y": 10, "w": 200, "h": 200},
        {"x": 40, "y": 40, "w": 50, "h": 50},
        {"x": 250, "y": 10, "w": 100, "h": 100},
    ]
    kept = ImageCropper._suppress_contained_rects(rects)
    assert len(kept) == 2
    assert all(r["w"] >= 100 for r in kept)


def test_extract_crop_near_zero_angle_fast_path():
    img = np.zeros((200, 200, 3), dtype=np.uint8)
    img[50:110, 40:140] = (10, 200, 50)
    rect = {
        "x": 40, "y": 50, "w": 100, "h": 60,
        "rotated": {"cx": 90.0, "cy": 80.0, "w": 100.0, "h": 60.0, "angle": 0.1, "points": []}
    }
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=True, bg_type="light")
    assert crop is not None
    assert crop.shape == (60, 100, 3)
    assert tuple(crop[30, 50]) == (10, 200, 50)


def test_extract_crop_portrait_keeps_portrait_orientation():
    # 竖版照片 (w=60, h=100, angle=2°) 纠偏后应保持竖版，绝不被强行旋转 90° 放倒
    img = np.full((200, 200, 3), 255, dtype=np.uint8)
    img[50:150, 70:130] = (30, 60, 200)
    rect = {
        "x": 70, "y": 50, "w": 60, "h": 100,
        "rotated": {"cx": 100.0, "cy": 100.0, "w": 60.0, "h": 100.0, "angle": 2.0, "points": []}
    }
    crop = ImageCropper.extract_crop(img, rect, 1.0, 1.0, auto_rotate=True, bg_type="light")
    assert crop is not None
    assert crop.shape[0] == 100 and crop.shape[1] == 60


def test_detect_rects_splits_adjacent_photos_merged_by_light_border():
    # 模拟两张通过浅色泛黄白边 (灰度 205) 横向粘连的照片，主体较暗 (灰度 90)，背景 235
    gray = np.full((300, 500), 235, dtype=np.uint8)
    gray[60:220, 40:440] = 205  # 粘连在一起的白边
    gray[75:205, 55:225] = 90   # 左图核心
    gray[75:205, 255:425] = 90  # 右图核心
    _, thresh = ImageCropper.process_preview(gray, 3, 215, "light", threshold_mode="fixed")
    rects, _ = ImageCropper.detect_rects(
        thresh, min_area_pct=1.0, max_area_pct=80.0, padding=0,
        image_gray=gray, bg_type="light", used_threshold=215,
    )
    assert len(rects) == 2
    assert rects[0]["x"] < rects[1]["x"]






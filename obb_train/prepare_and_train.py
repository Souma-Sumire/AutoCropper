"""AutoCropper OBB 一键数据准备、合成扩增、训练与 ONNX 导出脚本。

流程：
1. 读取 obb_train/raw_images 与 obb_train/raw_labels 中的人工标注
2. 从已框选的真实照片中透视抠图，按扫描页真实排版规则合成扩增训练集与验证集
3. 生成 dataset_obb.yaml 并调用 Ultralytics YOLO11n-OBB 训练
4. 导出固定输入 [1, 3, 1024, 1024] 的 ONNX 模型并复制到 models/photo_obb.onnx
"""

from __future__ import annotations

import argparse
import math
import os
import random
import shutil
from pathlib import Path

import cv2
import numpy as np
import yaml

BASE_DIR = Path(__file__).resolve().parent
REPO_ROOT = BASE_DIR.parent
RAW_IMG_DIR = BASE_DIR / "raw_images"
RAW_LBL_DIR = BASE_DIR / "raw_labels"
DATASET_DIR = BASE_DIR / "dataset"
RUNS_DIR = BASE_DIR / "runs"
MODEL_OUT_PATH = REPO_ROOT / "models" / "photo_obb.onnx"

IMAGE_EXTS = {".jpg", ".jpeg", ".png", ".bmp", ".webp", ".tif", ".tiff"}
PAGE_W, PAGE_H = 1200, 1600


def imread_unicode(path: Path) -> np.ndarray | None:
    data = np.fromfile(str(path), dtype=np.uint8)
    if data.size == 0:
        return None
    return cv2.imdecode(data, cv2.IMREAD_COLOR)


def imwrite_unicode(path: Path, img: np.ndarray, quality: int = 92) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    ok, buf = cv2.imencode(".jpg", img, [int(cv2.IMWRITE_JPEG_QUALITY), quality])
    if ok:
        buf.tofile(str(path))


def load_obb_labels(lbl_path: Path) -> list[np.ndarray]:
    if not lbl_path.exists():
        return []
    boxes: list[np.ndarray] = []
    for line in lbl_path.read_text(encoding="utf-8").splitlines():
        parts = line.strip().split()
        if len(parts) != 9:
            continue
        coords = [float(v) for v in parts[1:]]
        pts = np.array(coords, dtype=np.float32).reshape(4, 2)
        boxes.append(pts)
    return boxes


def save_obb_labels(lbl_path: Path, norm_boxes: list[np.ndarray]) -> None:
    lbl_path.parent.mkdir(parents=True, exist_ok=True)
    lines = []
    for pts in norm_boxes:
        clipped = np.clip(pts, 0.0, 1.0)
        flat = " ".join(f"{x:.6f} {y:.6f}" for x, y in clipped)
        lines.append(f"0 {flat}")
    lbl_path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")


def extract_crops_from_labeled(pairs: list[tuple[Path, list[np.ndarray]]]) -> list[np.ndarray]:
    """从用户标注的旋转框中透视抠出单张真实照片作为合成素材库。"""
    crops: list[np.ndarray] = []
    for img_path, boxes in pairs:
        img = imread_unicode(img_path)
        if img is None:
            continue
        h, w = img.shape[:2]
        for norm_pts in boxes:
            pts = norm_pts.copy()
            pts[:, 0] *= w
            pts[:, 1] *= h
            cw = int(round(np.linalg.norm(pts[1] - pts[0])))
            ch = int(round(np.linalg.norm(pts[2] - pts[1])))
            if cw < 40 or ch < 40:
                continue
            dst = np.array([[0, 0], [cw - 1, 0], [cw - 1, ch - 1], [0, ch - 1]], dtype=np.float32)
            mat = cv2.getPerspectiveTransform(pts.astype(np.float32), dst)
            crop = cv2.warpPerspective(img, mat, (cw, ch), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_REPLICATE)
            # 统一缩放到合理上限，避免 600DPI 单张图过大
            max_side = max(crop.shape[:2])
            if max_side > 900:
                scale = 900.0 / max_side
                crop = cv2.resize(crop, (int(crop.shape[1] * scale), int(crop.shape[0] * scale)), interpolation=cv2.INTER_AREA)
            crops.append(crop)
    return crops


def make_background(rng: random.Random) -> np.ndarray:
    """按指南分布生成底板：60%浅灰/纯白扫描盖板，25%泛黄旧相册，15%深色/杂色底板。"""
    roll = rng.random()
    bg = np.zeros((PAGE_H, PAGE_W, 3), dtype=np.float32)
    if roll < 0.60:
        base = rng.randint(224, 252)
        bg[:, :] = (base, base, base)
        noise = np.random.normal(0, rng.uniform(1.0, 4.5), (PAGE_H, PAGE_W, 1)).astype(np.float32)
        bg += noise
    elif roll < 0.85:
        b = rng.randint(185, 220)
        g = b + rng.randint(10, 22)
        r = b + rng.randint(18, 34)
        bg[:, :] = (b, g, r)
        noise = np.random.normal(0, rng.uniform(2.0, 6.0), (PAGE_H, PAGE_W, 3)).astype(np.float32)
        bg += noise
        if rng.random() < 0.5:
            cx = PAGE_W // 2 + rng.randint(-30, 30)
            cv2.line(bg, (cx, 0), (cx, PAGE_H), (b - 25, g - 25, r - 25), thickness=rng.randint(2, 6))
    else:
        b = rng.randint(30, 95)
        g = rng.randint(30, 95)
        r = rng.randint(30, 95)
        bg[:, :] = (b, g, r)
        noise = np.random.normal(0, rng.uniform(3.0, 8.0), (PAGE_H, PAGE_W, 3)).astype(np.float32)
        bg += noise

    # 弱边角渐变阴影
    if rng.random() < 0.6:
        yy, xx = np.mgrid[0:PAGE_H, 0:PAGE_W].astype(np.float32)
        dist = np.hypot((xx - PAGE_W / 2) / (PAGE_W / 2), (yy - PAGE_H / 2) / (PAGE_H / 2))
        vignette = 1.0 - np.clip(dist - 0.6, 0.0, 1.0) * rng.uniform(0.03, 0.12)
        bg *= vignette[:, :, None]

    return np.clip(bg, 0, 255).astype(np.uint8)


def augment_crop(crop: np.ndarray, rng: random.Random) -> np.ndarray:
    out = crop.copy()
    if rng.random() < 0.5:
        out = cv2.flip(out, 1)
    # 轻微亮度对比度
    alpha = rng.uniform(0.85, 1.15)
    beta = rng.uniform(-14, 14)
    out = np.clip(out.astype(np.float32) * alpha + beta, 0, 255).astype(np.uint8)
    # 20% 泛黄/低对比度褪色
    if rng.random() < 0.20:
        out = cv2.addWeighted(out, 0.78, np.full_like(out, (205, 222, 232)), 0.22, 0)
    # 40% 顶部高光渐变模拟天空接近盖板亮度
    if rng.random() < 0.40:
        h, w = out.shape[:2]
        band_h = max(10, int(h * rng.uniform(0.15, 0.35)))
        grad = np.linspace(rng.uniform(0.45, 0.75), 0.0, band_h, dtype=np.float32)[:, None, None]
        sky = np.full((band_h, w, 3), rng.randint(215, 240), dtype=np.float32)
        top = out[:band_h].astype(np.float32)
        out[:band_h] = np.clip(top * (1.0 - grad) + sky * grad, 0, 255).astype(np.uint8)
    return out


def paste_rotated_crop(
    canvas: np.ndarray,
    crop: np.ndarray,
    cx: float,
    cy: float,
    target_w: int,
    target_h: int,
    angle_deg: float,
    add_edge_shadow: bool = False,
) -> np.ndarray | None:
    """将子图按中心/宽高/旋转角贴到画布上，返回归一化四顶点坐标。"""
    if target_w < 24 or target_h < 24:
        return None
    resized = cv2.resize(crop, (target_w, target_h), interpolation=cv2.INTER_AREA)
    if add_edge_shadow:
        cv2.rectangle(resized, (0, 0), (target_w - 1, target_h - 1), (185, 185, 185), 1)

    rad = math.radians(angle_deg)
    cos_a, sin_a = math.cos(rad), math.sin(rad)
    hw, hh = target_w / 2.0, target_h / 2.0
    local_pts = np.array([[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]], dtype=np.float32)
    rot_pts = np.zeros_like(local_pts)
    rot_pts[:, 0] = cx + local_pts[:, 0] * cos_a - local_pts[:, 1] * sin_a
    rot_pts[:, 1] = cy + local_pts[:, 0] * sin_a + local_pts[:, 1] * cos_a

    # 若严重越界则跳过
    if (
        rot_pts[:, 0].min() < -15
        or rot_pts[:, 0].max() > PAGE_W + 15
        or rot_pts[:, 1].min() < -15
        or rot_pts[:, 1].max() > PAGE_H + 15
    ):
        return None

    src_pts = np.array([[0, 0], [target_w - 1, 0], [target_w - 1, target_h - 1], [0, target_h - 1]], dtype=np.float32)
    mat = cv2.getAffineTransform(src_pts[:3], rot_pts[:3])
    warped = cv2.warpAffine(resized, mat, (PAGE_W, PAGE_H), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_CONSTANT)

    mask = np.zeros((PAGE_H, PAGE_W), dtype=np.uint8)
    cv2.fillConvexPoly(mask, np.int32(np.round(rot_pts)), 255)
    canvas[mask > 0] = warped[mask > 0]

    norm_pts = rot_pts.copy()
    norm_pts[:, 0] /= PAGE_W
    norm_pts[:, 1] /= PAGE_H
    return np.clip(norm_pts, 0.0, 1.0)


def boxes_overlap(rect_a: tuple[float, float, float, float], placed: list[tuple[float, float, float, float]], margin: float = 0.0) -> bool:
    ax, ay, aw, ah = rect_a
    for bx, by, bw, bh in placed:
        if abs(ax - bx) * 2 < (aw + bw + margin) and abs(ay - by) * 2 < (ah + bh + margin):
            return True
    return False


def synthesize_page(crops: list[np.ndarray], rng: random.Random) -> tuple[np.ndarray, list[np.ndarray]]:
    bg = make_background(rng)
    labels: list[np.ndarray] = []
    mode_roll = rng.random()

    if mode_roll < 0.30:
        # 规整网格 2x2 ~ 4x4，偏斜 ±4°
        rows = rng.randint(2, 4)
        cols = rng.randint(2, 3)
        cell_w = (PAGE_W - 80) / cols
        cell_h = (PAGE_H - 80) / rows
        for r in range(rows):
            for c in range(cols):
                if rng.random() < 0.12:
                    continue
                crop = augment_crop(rng.choice(crops), rng)
                ch, cw = crop.shape[:2]
                scale = min((cell_w * rng.uniform(0.75, 0.92)) / cw, (cell_h * rng.uniform(0.75, 0.92)) / ch)
                tw, th = int(cw * scale), int(ch * scale)
                cx = 40 + (c + 0.5) * cell_w + rng.uniform(-10, 10)
                cy = 40 + (r + 0.5) * cell_h + rng.uniform(-10, 10)
                pts = paste_rotated_crop(bg, crop, cx, cy, tw, th, rng.uniform(-4.0, 4.0))
                if pts is not None:
                    labels.append(pts)

    elif mode_roll < 0.60:
        # 无缝砖墙拼贴（紧贴错位摆放，零缝隙 + 微弱纸边阴影）
        y_cursor = rng.randint(30, 70)
        while y_cursor < PAGE_H - 220:
            row_h = rng.randint(240, 380)
            if y_cursor + row_h > PAGE_H - 30:
                break
            x_cursor = rng.randint(20, 60)
            while x_cursor < PAGE_W - 180:
                crop = augment_crop(rng.choice(crops), rng)
                ch, cw = crop.shape[:2]
                tw = int(row_h * (cw / max(1, ch)))
                tw = max(140, min(460, tw))
                if x_cursor + tw > PAGE_W - 20:
                    break
                pts = paste_rotated_crop(
                    bg,
                    crop,
                    x_cursor + tw / 2,
                    y_cursor + row_h / 2,
                    tw,
                    row_h,
                    rng.uniform(-1.5, 1.5),
                    add_edge_shadow=True,
                )
                if pts is not None:
                    labels.append(pts)
                x_cursor += tw + rng.randint(0, 2)
            y_cursor += row_h + rng.randint(0, 2)

    elif mode_roll < 0.85:
        # 高密度混合小照（10~20张紧凑混排，±15°）
        placed: list[tuple[float, float, float, float]] = []
        target_n = rng.randint(10, 20)
        for _ in range(target_n * 8):
            if len(labels) >= target_n:
                break
            crop = augment_crop(rng.choice(crops), rng)
            ch, cw = crop.shape[:2]
            tw = rng.randint(150, 280)
            th = int(tw * (ch / max(1, cw)))
            if th < 100 or th > 360:
                continue
            ang = rng.uniform(-15.0, 15.0)
            rad = abs(math.radians(ang))
            bw = tw * math.cos(rad) + th * math.sin(rad)
            bh = tw * math.sin(rad) + th * math.cos(rad)
            cx = rng.uniform(bw / 2 + 20, PAGE_W - bw / 2 - 20)
            cy = rng.uniform(bh / 2 + 20, PAGE_H - bh / 2 - 20)
            if boxes_overlap((cx, cy, bw, bh), placed, margin=2.0):
                continue
            pts = paste_rotated_crop(bg, crop, cx, cy, tw, th, ang, add_edge_shadow=True)
            if pts is not None:
                placed.append((cx, cy, bw, bh))
                labels.append(pts)

    else:
        # 自由散落大倾角（3~8张旋转 ±45°）
        placed = []
        target_n = rng.randint(4, 8)
        for _ in range(target_n * 12):
            if len(labels) >= target_n:
                break
            crop = augment_crop(rng.choice(crops), rng)
            ch, cw = crop.shape[:2]
            tw = rng.randint(220, 420)
            th = int(tw * (ch / max(1, cw)))
            if th < 140 or th > 520:
                continue
            ang = rng.uniform(-45.0, 45.0)
            rad = abs(math.radians(ang))
            bw = tw * math.cos(rad) + th * math.sin(rad)
            bh = tw * math.sin(rad) + th * math.cos(rad)
            if bw > PAGE_W - 60 or bh > PAGE_H - 60:
                continue
            cx = rng.uniform(bw / 2 + 25, PAGE_W - bw / 2 - 25)
            cy = rng.uniform(bh / 2 + 25, PAGE_H - bh / 2 - 25)
            if boxes_overlap((cx, cy, bw, bh), placed, margin=12.0):
                continue
            pts = paste_rotated_crop(bg, crop, cx, cy, tw, th, ang, add_edge_shadow=True)
            if pts is not None:
                placed.append((cx, cy, bw, bh))
                labels.append(pts)

    return bg, labels


def prepare_dataset(synth_train: int, synth_val: int, seed: int = 42) -> Path:
    rng = random.Random(seed)
    np.random.seed(seed)

    labeled_pairs: list[tuple[Path, list[np.ndarray]]] = []
    for p in sorted(RAW_IMG_DIR.iterdir(), key=lambda x: x.name.lower()):
        if not p.is_file() or p.suffix.lower() not in IMAGE_EXTS:
            continue
        boxes = load_obb_labels(RAW_LBL_DIR / f"{p.stem}.txt")
        if boxes:
            labeled_pairs.append((p, boxes))

    if not labeled_pairs:
        raise RuntimeError(
            "未检测到任何已标注的图片！请先双击运行 1_开始标注.bat，像裁剪图片一样框选照片后再启动训练。"
        )

    total_boxes = sum(len(b) for _, b in labeled_pairs)
    print(f"[数据准备] 发现已标注扫描页 {len(labeled_pairs)} 张，共框选 {total_boxes} 张照片。")

    if DATASET_DIR.exists():
        shutil.rmtree(DATASET_DIR)
    for split in ("train", "val"):
        (DATASET_DIR / "images" / split).mkdir(parents=True, exist_ok=True)
        (DATASET_DIR / "labels" / split).mkdir(parents=True, exist_ok=True)

    # 1. 真实扫描页入库（按比例拆分 train / val，至少保证 1 张进 val）
    indices = list(range(len(labeled_pairs)))
    rng.shuffle(indices)
    val_count = max(1, len(indices) // 5)
    val_idx_set = set(indices[:val_count])

    for i, (img_path, boxes) in enumerate(labeled_pairs):
        img = imread_unicode(img_path)
        if img is None:
            continue
        h, w = img.shape[:2]
        scale = min(1.0, 1600.0 / max(h, w))
        if scale < 1.0:
            img = cv2.resize(img, (int(w * scale), int(h * scale)), interpolation=cv2.INTER_AREA)

        split = "val" if i in val_idx_set else "train"
        stem = f"real_{i:04d}_{img_path.stem}"
        imwrite_unicode(DATASET_DIR / "images" / split / f"{stem}.jpg", img)
        save_obb_labels(DATASET_DIR / "labels" / split / f"{stem}.txt", boxes)

        # 若真实样本极少，也放入 train 一份（含水平翻转），防止训练集丢失该页特征
        if split == "val" and len(labeled_pairs) <= 4:
            flipped = cv2.flip(img, 1)
            f_boxes = [np.column_stack([1.0 - b[:, 0], b[:, 1]]) for b in boxes]
            imwrite_unicode(DATASET_DIR / "images" / "train" / f"{stem}_flip.jpg", flipped)
            save_obb_labels(DATASET_DIR / "labels" / "train" / f"{stem}_flip.txt", f_boxes)

    # 2. 透视抠出单张照片进行高仿真扫描页合成扩增
    if synth_train > 0 or synth_val > 0:
        crops = extract_crops_from_labeled(labeled_pairs)
        print(f"[数据合成] 成功提取 {len(crops)} 张真实子图素材，开始合成扩增数据...")
        if crops:
            for split, count in (("train", synth_train), ("val", synth_val)):
                for idx in range(count):
                    page, lbls = synthesize_page(crops, rng)
                    if not lbls:
                        continue
                    stem = f"synth_{split}_{idx:05d}"
                    imwrite_unicode(DATASET_DIR / "images" / split / f"{stem}.jpg", page)
                    save_obb_labels(DATASET_DIR / "labels" / split / f"{stem}.txt", lbls)
                    done = idx + 1
                    if done % 50 == 0 or done == count:
                        print(f"[数据合成] {split} 集进度: {done}/{count}", flush=True)
                print(f"[数据合成] {split} 集已完成 {count} 张扫描页", flush=True)

    yaml_path = DATASET_DIR / "dataset_obb.yaml"
    yaml_cfg = {
        "path": str(DATASET_DIR.resolve()),
        "train": "images/train",
        "val": "images/val",
        "names": {0: "photo"},
    }
    yaml_path.write_text(yaml.safe_dump(yaml_cfg, sort_keys=False, allow_unicode=True), encoding="utf-8")
    return yaml_path


def train_and_export(yaml_path: Path, epochs: int, batch: int, device: str) -> None:
    import torch
    from ultralytics import YOLO

    if device == "auto":
        device = "0" if torch.cuda.is_available() else "cpu"
    print(f"[模型训练] 使用设备: {device} | epochs={epochs} | batch={batch}")

    base_weights = BASE_DIR / "yolo11n-obb.pt"
    model = YOLO(str(base_weights) if base_weights.exists() else "yolo11n-obb.pt")

    run_name = "photo_obb_v1"
    results = model.train(
        data=str(yaml_path),
        epochs=epochs,
        imgsz=1024,
        batch=batch,
        device=device,
        degrees=15.0,
        mosaic=0.5,
        mixup=0.0,
        hsv_s=0.5,
        hsv_v=0.4,
        close_mosaic=min(15, max(0, epochs // 5)),
        project=str(RUNS_DIR / "obb"),
        name=run_name,
        exist_ok=True,
    )

    best_pt = RUNS_DIR / "obb" / run_name / "weights" / "best.pt"
    if not best_pt.exists():
        raise FileNotFoundError(f"训练结束但未找到权重文件: {best_pt}")

    print(f"[模型导出] 正在导出 ONNX（固定 1024x1024, opset=17）...")
    best = YOLO(str(best_pt))
    exported = best.export(
        format="onnx",
        imgsz=1024,
        opset=17,
        simplify=True,
        dynamic=False,
    )
    exported_path = Path(str(exported))
    MODEL_OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(exported_path, MODEL_OUT_PATH)
    print(f"[完成] 模型已导出并保存至: {MODEL_OUT_PATH}")
    if results is not None and hasattr(results, "results_dict"):
        rd = results.results_dict
        map50 = rd.get("metrics/mAP50(B)", rd.get("metrics/mAP50(OBB)", "N/A"))
        map5095 = rd.get("metrics/mAP50-95(B)", rd.get("metrics/mAP50-95(OBB)", "N/A"))
        print(f"[验收指标] mAP50={map50} | mAP50-95={map5095}")


def main() -> None:
    parser = argparse.ArgumentParser(description="AutoCropper OBB 数据准备与训练导出")
    parser.add_argument("--epochs", type=int, default=80, help="训练轮数，默认 80")
    parser.add_argument("--batch", type=int, default=8, help="Batch 大小，8GB 显存建议 8")
    parser.add_argument("--device", type=str, default="auto", help="设备: auto / 0 / cpu")
    parser.add_argument("--synth-train", type=int, default=1500, help="合成训练集页数")
    parser.add_argument("--synth-val", type=int, default=200, help="合成验证集页数")
    parser.add_argument("--prepare-only", action="store_true", help="只准备数据集不启动训练")
    args = parser.parse_args()

    yaml_path = prepare_dataset(args.synth_train, args.synth_val)
    if args.prepare_only:
        print(f"[完成] 数据集已就绪: {yaml_path}")
        return
    train_and_export(yaml_path, args.epochs, args.batch, args.device)


if __name__ == "__main__":
    main()

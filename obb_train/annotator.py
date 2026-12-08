"""小白友好型旋转框（OBB）本地网页标注工具。

支持：
- 大图自动生成轻量预览缓存，浏览器秒开不卡顿
- 像裁剪图片一样拖拽画框、四角缩放、顶部手柄旋转
- 实时自动保存标准 Ultralytics YOLO-OBB 标签（0 x1 y1 x2 y2 x3 y3 x4 y4）
"""

from __future__ import annotations

import argparse
import os
import threading
import webbrowser
from pathlib import Path

from flask import Flask, jsonify, render_template, request, send_file
from PIL import Image

Image.MAX_IMAGE_PIXELS = None

BASE_DIR = Path(__file__).resolve().parent
DEFAULT_IMAGE_DIR = BASE_DIR / "raw_images"
DEFAULT_LABEL_DIR = BASE_DIR / "raw_labels"
PREVIEW_CACHE_DIR = BASE_DIR / "preview_cache"
IMAGE_EXTS = {".jpg", ".jpeg", ".png", ".bmp", ".webp", ".tif", ".tiff"}
PREVIEW_MAX_SIDE = 1800


def create_app(image_dir: Path, label_dir: Path) -> Flask:
    app = Flask(__name__, template_folder=str(BASE_DIR / "templates"))
    app.config["TEMPLATES_AUTO_RELOAD"] = True
    image_dir.mkdir(parents=True, exist_ok=True)
    label_dir.mkdir(parents=True, exist_ok=True)
    PREVIEW_CACHE_DIR.mkdir(parents=True, exist_ok=True)

    def list_images() -> list[Path]:
        files = [
            p
            for p in sorted(image_dir.iterdir(), key=lambda x: x.name.lower())
            if p.is_file() and p.suffix.lower() in IMAGE_EXTS
        ]
        return files

    def get_label_path(img_path: Path) -> Path:
        return label_dir / f"{img_path.stem}.txt"

    def count_boxes(label_path: Path) -> int:
        if not label_path.exists():
            return 0
        lines = [ln.strip() for ln in label_path.read_text(encoding="utf-8").splitlines() if ln.strip()]
        return len(lines)

    def ensure_preview(img_path: Path) -> tuple[Path, int, int]:
        """生成并缓存轻量预览图，返回 (预览图路径, 原图宽, 原图高)。"""
        cache_path = PREVIEW_CACHE_DIR / f"{img_path.stem}.jpg"
        with Image.open(img_path) as im:
            orig_w, orig_h = im.size
            if not cache_path.exists() or cache_path.stat().st_mtime < img_path.stat().st_mtime:
                rgb = im.convert("RGB")
                rgb.thumbnail((PREVIEW_MAX_SIDE, PREVIEW_MAX_SIDE), Image.Resampling.LANCZOS)
                rgb.save(cache_path, format="JPEG", quality=92)
        return cache_path, orig_w, orig_h

    @app.route("/")
    def index():
        return render_template("annotator.html")

    @app.route("/api/images")
    def api_images():
        items = []
        total_boxes = 0
        for p in list_images():
            n = count_boxes(get_label_path(p))
            total_boxes += n
            items.append({"name": p.name, "boxes": n})
        return jsonify({"images": items, "total_boxes": total_boxes})

    @app.route("/api/image/<path:filename>")
    def api_image_file(filename: str):
        target = (image_dir / filename).resolve()
        if not str(target).startswith(str(image_dir.resolve())) or not target.exists():
            return jsonify({"error": "图片不存在"}), 404
        cache_path, _, _ = ensure_preview(target)
        return send_file(cache_path, mimetype="image/jpeg")

    @app.route("/api/labels/<path:filename>", methods=["GET"])
    def api_get_labels(filename: str):
        target = (image_dir / filename).resolve()
        if not str(target).startswith(str(image_dir.resolve())) or not target.exists():
            return jsonify({"error": "图片不存在"}), 404
        _, orig_w, orig_h = ensure_preview(target)
        lbl_path = get_label_path(target)
        boxes = []
        if lbl_path.exists():
            for line in lbl_path.read_text(encoding="utf-8").splitlines():
                parts = line.strip().split()
                if len(parts) == 9:
                    coords = [float(v) for v in parts[1:]]
                    pts = [[coords[i], coords[i + 1]] for i in range(0, 8, 2)]
                    boxes.append({"points": pts})
        return jsonify({"boxes": boxes, "orig_width": orig_w, "orig_height": orig_h})

    @app.route("/api/labels/<path:filename>", methods=["POST"])
    def api_save_labels(filename: str):
        target = (image_dir / filename).resolve()
        if not str(target).startswith(str(image_dir.resolve())) or not target.exists():
            return jsonify({"error": "图片不存在"}), 404
        payload = request.get_json(silent=True) or {}
        boxes = payload.get("boxes", [])
        lines = []
        for box in boxes:
            pts = box.get("points", [])
            if len(pts) != 4:
                continue
            flat = []
            for x, y in pts:
                nx = max(0.0, min(1.0, float(x)))
                ny = max(0.0, min(1.0, float(y)))
                flat.append(f"{nx:.6f} {ny:.6f}")
            lines.append("0 " + " ".join(flat))
        lbl_path = get_label_path(target)
        lbl_path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")
        return jsonify({"ok": True, "count": len(lines)})

    return app


def main() -> None:
    parser = argparse.ArgumentParser(description="AutoCropper OBB 小白网页标注工具")
    parser.add_argument("--images", type=Path, default=DEFAULT_IMAGE_DIR, help="待标注图片目录")
    parser.add_argument("--labels", type=Path, default=DEFAULT_LABEL_DIR, help="标注标签保存目录")
    parser.add_argument("--port", type=int, default=5050, help="本地服务端口")
    parser.add_argument("--no-browser", action="store_true", help="不自动打开浏览器")
    args = parser.parse_args()

    app = create_app(args.images, args.labels)
    url = f"http://127.0.0.1:{args.port}"
    print(f"[标注工具] 图片目录: {args.images}")
    print(f"[标注工具] 标签目录: {args.labels}")
    print(f"[标注工具] 请在浏览器打开: {url}")

    if not args.no_browser:
        threading.Timer(1.0, lambda: webbrowser.open(url)).start()

    app.run(host="127.0.0.1", port=args.port, debug=False, use_reloader=False)


if __name__ == "__main__":
    main()

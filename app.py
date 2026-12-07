import os
import sys
import uuid
import json
import shutil
import base64
import zipfile
import threading
from collections import OrderedDict
from io import BytesIO
import time
import cv2
import numpy as np
from flask import Flask, request, jsonify, send_file, render_template
from cropper import ImageCropper


def get_resource_path(relative_path):
    """获取资源绝对路径，兼容常规运行与 PyInstaller 打包环境"""
    if getattr(sys, 'frozen', False) and hasattr(sys, '_MEIPASS'):
        base_path = sys._MEIPASS
    else:
        base_path = os.path.dirname(os.path.abspath(__file__))
    return os.path.join(base_path, relative_path)


template_dir = get_resource_path('templates')
static_dir = get_resource_path('static')
app = Flask(__name__, template_folder=template_dir, static_folder=static_dir)
app.config['SEND_FILE_MAX_AGE_DEFAULT'] = 0

UPLOAD_DIR = "temp_uploads"
OUTPUT_DIR = "output"
os.makedirs(UPLOAD_DIR, exist_ok=True)
os.makedirs(OUTPUT_DIR, exist_ok=True)


class _LRUCache:
    """线程安全轻量 LRU 缓存，避免拖动参数和导出时重复磁盘解码。"""

    def __init__(self, maxsize=16):
        self._maxsize = maxsize
        self._data = OrderedDict()
        self._lock = threading.Lock()

    def get(self, key):
        with self._lock:
            val = self._data.get(key)
            if val is not None:
                self._data.move_to_end(key)
            return val

    def put(self, key, val):
        with self._lock:
            self._data[key] = val
            self._data.move_to_end(key)
            while len(self._data) > self._maxsize:
                self._data.popitem(last=False)

    def pop(self, key):
        with self._lock:
            return self._data.pop(key, None)

    def clear_prefix(self, prefix):
        with self._lock:
            keys = [k for k in self._data if k[0] == prefix]
            for k in keys:
                self._data.pop(k, None)


_PREVIEW_CACHE = _LRUCache(maxsize=24)   # key: (session_id, file_id) -> (preview_bgr, preview_gray, orient_cache)
_ORIGINAL_CACHE = _LRUCache(maxsize=6)   # key: (session_id, file_id) -> original_bgr


def _read_meta(session_path):
    meta_path = os.path.join(session_path, "meta.json")
    if os.path.exists(meta_path):
        try:
            with open(meta_path, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            pass
    return {}


def _write_meta(session_path, meta):
    meta_path = os.path.join(session_path, "meta.json")
    with open(meta_path, "w", encoding="utf-8") as f:
        json.dump(meta, f, ensure_ascii=False)


def _get_cached_preview(session_id, file_id):
    """获取预览彩色图、灰度图及朝向缓存，优先命中内存缓存。"""
    key = (session_id, file_id)
    cached = _PREVIEW_CACHE.get(key)
    if cached is not None:
        return cached

    preview_path = os.path.join(UPLOAD_DIR, session_id, file_id, "preview.png")
    if not os.path.exists(preview_path):
        return None, None, None
    preview_img = ImageCropper.imread(preview_path)
    if preview_img is None:
        return None, None, None
    gray = cv2.cvtColor(preview_img, cv2.COLOR_BGR2GRAY)
    orient_cache = {}
    _PREVIEW_CACHE.put(key, (preview_img, gray, orient_cache))
    return preview_img, gray, orient_cache


def _load_original_image(session_id, file_id, session_path, meta):
    """获取原图（优先内存缓存，其次原始字节文件，最后兼容旧版 original.png / 本地 source_path）。"""
    key = (session_id, file_id)
    cached = _ORIGINAL_CACHE.get(key)
    if cached is not None:
        return cached

    img = None
    raw_name = meta.get("raw_file")
    if raw_name:
        raw_path = os.path.join(session_path, raw_name)
        if os.path.isfile(raw_path):
            img = ImageCropper.imread(raw_path)

    if img is None:
        legacy_path = os.path.join(session_path, "original.png")
        if os.path.isfile(legacy_path):
            img = ImageCropper.imread(legacy_path)

    if img is None:
        source_path = (meta.get("source_path") or "").strip()
        if source_path and os.path.isfile(source_path):
            img = ImageCropper.imread(source_path)

    if img is not None and meta.get("inverted"):
        img = cv2.rotate(img, cv2.ROTATE_180)

    if img is not None:
        _ORIGINAL_CACHE.put(key, img)
    return img


def choose_folder_dialog(title="选择文件夹"):
    """调出系统文件夹选择对话框，优先使用 tkinter，失败时在 Windows 下回退至 ctypes"""
    try:
        import tkinter as tk
        from tkinter import filedialog
        root = tk.Tk()
        root.withdraw()
        root.attributes('-topmost', True)
        folder = filedialog.askdirectory(title=title)
        root.destroy()
        if folder:
            return os.path.abspath(folder)
        return ""
    except Exception:
        pass

    if sys.platform == 'win32':
        try:
            import ctypes
            from ctypes import wintypes

            class BROWSEINFO(ctypes.Structure):
                _fields_ = [
                    ('hwndOwner', wintypes.HWND),
                    ('pidlRoot', wintypes.LPARAM),
                    ('pszDisplayName', wintypes.LPWSTR),
                    ('lpszTitle', wintypes.LPCWSTR),
                    ('ulFlags', wintypes.UINT),
                    ('lpfn', wintypes.LPVOID),
                    ('lParam', wintypes.LPARAM),
                    ('iImage', ctypes.c_int)
                ]

            BIF_RETURNONLYFSDIRS = 0x0001
            BIF_NEWDIALOGSTYLE = 0x0040
            bi = BROWSEINFO()
            bi.lpszTitle = title
            bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE
            pidl = ctypes.windll.shell32.SHBrowseForFolderW(ctypes.byref(bi))
            if pidl:
                path_buf = ctypes.create_unicode_buffer(260)
                ctypes.windll.shell32.SHGetPathFromIDListW(pidl, path_buf)
                ctypes.windll.ole32.CoTaskMemFree(pidl)
                if path_buf.value:
                    return os.path.abspath(path_buf.value)
        except Exception:
            pass
    return ""


def choose_files_dialog(title="选择要裁剪的本地图片"):
    """调出系统文件选择对话框，优先使用 tkinter，返回选择的绝对路径列表"""
    try:
        import tkinter as tk
        from tkinter import filedialog
        root = tk.Tk()
        root.withdraw()
        root.attributes('-topmost', True)
        filetypes = [
            ("图片文件", "*.jpg *.jpeg *.png *.bmp *.webp *.tif *.tiff"),
            ("所有文件", "*.*")
        ]
        files = filedialog.askopenfilenames(title=title, filetypes=filetypes)
        root.destroy()
        if files:
            return [os.path.abspath(f) for f in files]
        return []
    except Exception:
        pass
    return []


def cleanup_temp_uploads(max_age_hours=24):
    """扫描并清理超过指定时长的临时上传会话目录，返回清理的目录数量与释放字节数"""
    if not os.path.exists(UPLOAD_DIR):
        return 0, 0
    now = time.time()
    max_age_sec = max_age_hours * 3600
    cleaned_count = 0
    freed_bytes = 0

    try:
        for entry in os.scandir(UPLOAD_DIR):
            if entry.is_dir():
                try:
                    stat = entry.stat()
                    if now - stat.st_mtime >= max_age_sec:
                        dir_size = 0
                        for root, _, files in os.walk(entry.path):
                            for f in files:
                                try:
                                    dir_size += os.path.getsize(os.path.join(root, f))
                                except Exception:
                                    pass
                        shutil.rmtree(entry.path, ignore_errors=True)
                        cleaned_count += 1
                        freed_bytes += dir_size
                except Exception:
                    pass
    except Exception:
        pass
    return cleaned_count, freed_bytes


@app.route('/')
def index():
    return render_template('index.html', title="AutoCropper Local Debugger")


@app.route('/api/ping', methods=['GET'])
def ping():
    return jsonify({"status": "ok", "message": "服务在线"})


def _process_and_store_image(session_id, original_img, filename, source_path="", source_dir="", raw_bytes=None):
    """存储原图（零重编码）、生成预览图并写入内存缓存与元数据。"""
    file_id = str(uuid.uuid4())
    session_path = os.path.join(UPLOAD_DIR, session_id, file_id)
    os.makedirs(session_path, exist_ok=True)

    raw_file = ""
    if raw_bytes is not None:
        ext = os.path.splitext(filename)[1].lower() or ".bin"
        if ext not in (".jpg", ".jpeg", ".png", ".bmp", ".webp", ".tif", ".tiff"):
            ext = ".bin"
        raw_file = f"original_raw{ext}"
        with open(os.path.join(session_path, raw_file), "wb") as f:
            f.write(raw_bytes)
    elif not (source_path and os.path.isfile(source_path)):
        raw_file = "original.png"
        ImageCropper.imwrite(os.path.join(session_path, raw_file), original_img)

    h, w = original_img.shape[:2]
    preview_img, _ = ImageCropper.resize_to_limit(original_img, max_height=1600)
    prev_h, prev_w = preview_img.shape[:2]
    # 使用无压缩 PNG 极速落盘临时预览图（比压缩级别 3 快 10x+）
    ok, prev_buf = cv2.imencode(".png", preview_img, [cv2.IMWRITE_PNG_COMPRESSION, 0])
    if ok:
        with open(os.path.join(session_path, "preview.png"), "wb") as f:
            f.write(prev_buf.tobytes())
    else:
        ImageCropper.imwrite(os.path.join(session_path, "preview.png"), preview_img)

    gray = cv2.cvtColor(preview_img, cv2.COLOR_BGR2GRAY)
    auto_thresh = ImageCropper.estimate_best_threshold(gray, "light")

    # 写入内存缓存，后续预览与导出零磁盘解码
    key = (session_id, file_id)
    _PREVIEW_CACHE.put(key, (preview_img, gray, {}))
    _ORIGINAL_CACHE.put(key, original_img)

    resolved_source_dir = ""
    if source_dir and source_dir.strip():
        resolved_source_dir = os.path.abspath(source_dir.strip().strip('"').strip("'"))
    elif source_path and source_path.strip():
        resolved_source_dir = os.path.abspath(os.path.dirname(source_path.strip().strip('"').strip("'")))

    meta = {
        "filename": filename,
        "source_path": source_path,
        "source_dir": resolved_source_dir,
        "raw_file": raw_file,
        "orig_w": w,
        "orig_h": h,
        "preview_w": prev_w,
        "preview_h": prev_h,
        "inverted": False,
    }
    _write_meta(session_path, meta)

    thumb_url = f"/api/get_file_preview?session_id={session_id}&file_id={file_id}&v={int(time.time() * 1000)}"
    return {
        "session_id": session_id,
        "file_id": file_id,
        "filename": filename,
        "source_path": source_path,
        "source_dir": resolved_source_dir,
        "width": w,
        "height": h,
        "thumbnail": thumb_url,
        "suggested_threshold": auto_thresh
    }


@app.route('/api/upload', methods=['POST'])
def upload_image():
    if 'file' not in request.files:
        return jsonify({"error": "没有上传文件"}), 400
    file = request.files['file']
    if file.filename == '':
        return jsonify({"error": "未选择文件名"}), 400

    session_id = request.form.get("session_id")
    if not session_id:
        session_id = str(uuid.uuid4())

    source_path = request.form.get("source_path", "").strip()
    source_dir = request.form.get("source_dir", "").strip()

    file_bytes = file.read()
    nparr = np.frombuffer(file_bytes, np.uint8)
    original_img = cv2.imdecode(nparr, cv2.IMREAD_COLOR)
    if original_img is None:
        return jsonify({"error": "无效的图片格式"}), 400

    result = _process_and_store_image(
        session_id,
        original_img,
        file.filename,
        source_path=source_path,
        source_dir=source_dir,
        raw_bytes=file_bytes,
    )
    return jsonify(result)


@app.route('/api/pick_images', methods=['POST'])
def pick_images():
    data = request.get_json() or {}
    session_id = data.get("session_id")
    if not session_id:
        session_id = str(uuid.uuid4())

    paths = choose_files_dialog(title="选择要裁剪的本地图片")
    if not paths:
        return jsonify({"files": [], "cancelled": True, "session_id": session_id})

    def _load_one(p):
        if not os.path.isfile(p):
            return None
        img = ImageCropper.imread(p)
        if img is None:
            return None
        return _process_and_store_image(
            session_id, img, os.path.basename(p), source_path=p, source_dir=os.path.dirname(p)
        )

    if len(paths) > 1:
        futures = [ImageCropper._executor.submit(_load_one, p) for p in paths]
        results = [r for r in (f.result() for f in futures) if r is not None]
    else:
        item = _load_one(paths[0])
        results = [item] if item is not None else []

    return jsonify({
        "session_id": session_id,
        "files": results,
        "count": len(results),
        "cancelled": False
    })


@app.route('/api/pick_folder', methods=['POST'])
def pick_folder():
    data = request.get_json() or {}
    title = data.get("title", "选择保存切片的目标文件夹")
    path = choose_folder_dialog(title=title)
    return jsonify({
        "folder": path or "",
        "cancelled": not bool(path)
    })


@app.route('/api/open_folder', methods=['POST'])
def open_folder():
    data = request.get_json() or {}
    folder_path = (data.get("path") or "").strip().strip('"').strip("'")
    if not folder_path:
        return jsonify({"success": False, "error": "未提供文件夹路径"}), 400

    abs_path = os.path.abspath(os.path.normpath(folder_path))
    if not os.path.exists(abs_path):
        return jsonify({"success": False, "error": f"指定路径不存在: {abs_path}"}), 404

    target_dir = abs_path if os.path.isdir(abs_path) else os.path.dirname(abs_path)
    try:
        if sys.platform == 'win32':
            os.startfile(target_dir)
        elif sys.platform == 'darwin':
            import subprocess
            subprocess.Popen(['open', target_dir])
        else:
            import subprocess
            subprocess.Popen(['xdg-open', target_dir])
        return jsonify({"success": True, "path": target_dir})
    except Exception as e:
        return jsonify({"success": False, "error": f"打开文件夹失败: {str(e)}"}), 500


@app.route('/api/estimate_threshold', methods=['POST'])
def estimate_threshold():
    data = request.get_json() or {}
    session_id = data.get("session_id")
    file_id = data.get("file_id")
    bg_type = data.get("bg_type", "light")

    preview_img, gray, _ = _get_cached_preview(session_id, file_id)
    if preview_img is None:
        return jsonify({"error": "找不到预览文件"}), 404

    best_thresh = ImageCropper.estimate_best_threshold(gray, bg_type)
    return jsonify({"threshold": best_thresh})


def _invert_image_files(session_id, file_id):
    """将预览图旋转 180 度并在元数据标记原图倒置（零原图磁盘重写），返回新的 preview_img 与缩略图 URL。"""
    session_path = os.path.join(UPLOAD_DIR, session_id, file_id)
    preview_path = os.path.join(session_path, "preview.png")

    preview_img, _, _ = _get_cached_preview(session_id, file_id)
    if preview_img is not None:
        preview_img = cv2.rotate(preview_img, cv2.ROTATE_180)
        gray = cv2.cvtColor(preview_img, cv2.COLOR_BGR2GRAY)
        _PREVIEW_CACHE.put((session_id, file_id), (preview_img, gray, {}))
        ok, prev_buf = cv2.imencode(".png", preview_img, [cv2.IMWRITE_PNG_COMPRESSION, 0])
        if ok:
            with open(preview_path, "wb") as f:
                f.write(prev_buf.tobytes())
        else:
            ImageCropper.imwrite(preview_path, preview_img)

    # 若原图在内存缓存中同步旋转，磁盘原图仅通过 meta["inverted"] 延迟生效
    orig_cached = _ORIGINAL_CACHE.get((session_id, file_id))
    if orig_cached is not None:
        _ORIGINAL_CACHE.put((session_id, file_id), cv2.rotate(orig_cached, cv2.ROTATE_180))

    meta = _read_meta(session_path)
    meta["inverted"] = not meta.get("inverted", False)
    _write_meta(session_path, meta)

    new_thumb = f"/api/get_file_preview?session_id={session_id}&file_id={file_id}&v={int(time.time() * 1000)}" if preview_img is not None else ""
    return preview_img, new_thumb


def _predict_rects_orientation(preview_img, rects, auto_rotate, bg_type, orient_cache=None):
    """并发预测一批非排除选框的朝向；支持按量化几何键缓存，避免拖动滑块时重复推理。"""
    results = []
    pending_rects = []
    pending_keys = []
    pending_crops = []

    for r in rects:
        if r.get("excluded"):
            continue
        cache_key = (
            int(r.get("x", 0)) // 12,
            int(r.get("y", 0)) // 12,
            int(r.get("w", 0)) // 12,
            int(r.get("h", 0)) // 12,
            bool(auto_rotate),
        )
        if orient_cache is not None and cache_key in orient_cache:
            results.append((r, orient_cache[cache_key]))
            continue
        crop = ImageCropper.extract_crop(
            preview_img, r, scale_x=1.0, scale_y=1.0, auto_rotate=auto_rotate, bg_type=bg_type, fast=True
        )
        if crop is not None and crop.size > 0:
            pending_rects.append(r)
            pending_keys.append(cache_key)
            pending_crops.append(crop)

    if pending_crops:
        degs = ImageCropper.predict_orientations_batch(pending_crops)
        for r, k, d in zip(pending_rects, pending_keys, degs):
            if orient_cache is not None:
                orient_cache[k] = d
            results.append((r, d))

    return [r for r, _ in results], [d for _, d in results]


@app.route('/api/auto_orient', methods=['POST'])
def auto_orient():
    data = request.get_json() or {}
    session_id = data.get("session_id")
    file_id = data.get("file_id")
    rects = data.get("rects", [])
    bg_type = data.get("bg_type", "light")
    auto_rotate = bool(data.get("auto_rotate", True))

    preview_img, _, _ = _get_cached_preview(session_id, file_id)
    if preview_img is None:
        return jsonify({"error": "找不到预览文件"}), 404

    valid_count = sum(1 for r in rects if not r.get("excluded"))
    active_rects, degs = _predict_rects_orientation(preview_img, rects, auto_rotate, bg_type)
    changed_count = 0
    for r, predicted_deg in zip(active_rects, degs):
        if predicted_deg != 0:
            current_orient = int(r.get("orient", 0) or 0)
            r["orient"] = (current_orient + predicted_deg) % 360
            changed_count += 1

    # 规则：如果扫描结果超过半数的切片都需要倒置，则大图应该倒置
    image_rotated = False
    new_thumbnail = None
    inverted_count = sum(1 for r in rects if not r.get("excluded") and int(r.get("orient", 0) or 0) == 180)
    if valid_count > 0 and inverted_count > valid_count / 2:
        preview_img, new_thumbnail = _invert_image_files(session_id, file_id)
        if preview_img is not None:
            image_rotated = True
            img_h, img_w = preview_img.shape[:2]
            # rotate_rects_180 已精确映射坐标并将各切片朝向翻转 180°，无需重跑人脸推理
            rects = ImageCropper.rotate_rects_180(rects, img_w, img_h)

    msg = f"检测到超过半数切片倒置（{inverted_count}/{valid_count}），已将大图旋转180°正向放置并校正切片。" if image_rotated else f"已智能校正 {changed_count} 张照片的朝向。"
    resp = {
        "rects": rects,
        "changed_count": changed_count,
        "image_rotated": image_rotated,
        "message": msg
    }
    if image_rotated and new_thumbnail:
        resp["thumbnail"] = new_thumbnail

    return jsonify(resp)


@app.route('/api/preview', methods=['POST'])
def preview_crops():
    data = request.get_json() or {}
    session_id = data.get("session_id")
    file_id = data.get("file_id")
    blur_kernel = int(data.get("blur_kernel", 3))
    threshold_val = int(data.get("threshold", 200))
    threshold_mode = data.get("threshold_mode", "fixed")
    morph_size = int(data.get("morph_size", 0))
    bg_type = data.get("bg_type", "light")
    min_area_pct = float(data.get("min_area_pct", 0.25))
    max_area_pct = float(data.get("max_area_pct", 80.0))
    padding = int(data.get("padding", 2))
    debug_mode = data.get("debug_mode", "original")
    allow_auto_invert = bool(data.get("allow_auto_invert", True))

    preview_img, gray, orient_cache = _get_cached_preview(session_id, file_id)
    if preview_img is None:
        return jsonify({"error": "找不到预览文件，会话可能失效"}), 404

    auto_rotate = bool(data.get("auto_rotate", True))

    start_time = time.time()
    blurred, thresh = ImageCropper.process_preview(
        gray,
        blur_kernel,
        threshold_val,
        bg_type,
        threshold_mode=threshold_mode,
        morph_size=morph_size,
        image_bgr=preview_img,
    )
    used_th = ImageCropper.estimate_best_threshold(gray, bg_type) if threshold_mode == "otsu" else threshold_val
    rects, filtered_count = ImageCropper.detect_rects(
        thresh, min_area_pct, max_area_pct, padding,
        image_gray=blurred, bg_type=bg_type, used_threshold=used_th,
    )

    # 并发自动识别并纠正朝向（复用位置未变选框的朝向缓存）
    if auto_rotate and rects:
        active_rects, degs = _predict_rects_orientation(preview_img, rects, True, bg_type, orient_cache=orient_cache)
        for r, deg in zip(active_rects, degs):
            if deg != 0:
                r["orient"] = deg

    # 规则：如果扫描结果超过半数的切片都需要倒置，则大图应该倒置
    image_rotated = False
    new_thumbnail = None
    valid_rects = [r for r in rects if not r.get("excluded")]
    inverted_count = sum(1 for r in valid_rects if int(r.get("orient", 0) or 0) == 180)

    if allow_auto_invert and len(valid_rects) > 0 and inverted_count > len(valid_rects) / 2:
        preview_img, new_thumbnail = _invert_image_files(session_id, file_id)
        if preview_img is not None:
            image_rotated = True
            img_h, img_w = preview_img.shape[:2]
            rects = ImageCropper.rotate_rects_180(rects, img_w, img_h)
            if debug_mode in ("threshold", "blurred"):
                blurred = cv2.rotate(blurred, cv2.ROTATE_180)
                thresh = cv2.rotate(thresh, cv2.ROTATE_180)

    elapsed_ms = int((time.time() - start_time) * 1000)

    debug_image_base64 = ""
    if debug_mode == "threshold":
        _, buffer = cv2.imencode('.png', thresh, [cv2.IMWRITE_PNG_COMPRESSION, 1])
        debug_image_base64 = f"data:image/png;base64,{base64.b64encode(buffer).decode('utf-8')}"
    elif debug_mode == "blurred":
        _, buffer = cv2.imencode('.png', blurred, [cv2.IMWRITE_PNG_COMPRESSION, 1])
        debug_image_base64 = f"data:image/png;base64,{base64.b64encode(buffer).decode('utf-8')}"

    invert_notice = f" 检测到超过半数切片倒置（{inverted_count}/{len(valid_rects)}），已将大图旋转180°正向放置。" if image_rotated else ""
    log_msg = f"检测到轮廓 {len(rects) + filtered_count} 个。保留 {len(rects)} 个，过滤噪点 {filtered_count} 个。模式: {threshold_mode}，耗时: {elapsed_ms}ms。{invert_notice}"

    resp = {
        "rects": rects,
        "debug_image": debug_image_base64,
        "log": log_msg,
        "image_rotated": image_rotated
    }
    if image_rotated and new_thumbnail:
        resp["thumbnail"] = new_thumbnail

    return jsonify(resp)


def _collect_cropped_items(session_id, files, naming_template=None, ext="jpg"):
    """从会话原图按 rects 并行提取裁剪结果。返回每个裁剪项的字典信息，包含 source_dir。"""
    all_cropped_items = []
    ext_clean = ext.lower().lstrip(".")

    for f in files:
        file_id = f.get("file_id")
        filename = f.get("filename", "image.png")
        rects = f.get("rects", [])
        bg_type = f.get("bg_type", "light")
        auto_rotate = f.get("auto_rotate", True)
        source_dir = (f.get("source_dir") or "").strip()
        name_prefix, _ = os.path.splitext(filename)

        session_path = os.path.join(UPLOAD_DIR, session_id, file_id)
        meta = _read_meta(session_path)

        if not source_dir:
            source_dir = (meta.get("source_dir") or "").strip()
            if not source_dir and meta.get("source_path"):
                source_dir = os.path.dirname(meta.get("source_path")).strip()

        if source_dir:
            source_dir = os.path.abspath(os.path.normpath(source_dir.strip().strip('"').strip("'")))

        original_img = _load_original_image(session_id, file_id, session_path, meta)
        if original_img is None:
            continue

        orig_h, orig_w = original_img.shape[:2]
        prev_w = meta.get("preview_w")
        prev_h = meta.get("preview_h")
        if not prev_w or not prev_h:
            preview_img, _, _ = _get_cached_preview(session_id, file_id)
            if preview_img is None:
                continue
            prev_h, prev_w = preview_img.shape[:2]

        if prev_w <= 0 or prev_h <= 0:
            continue
        scale_x = orig_w / prev_w
        scale_y = orig_h / prev_h

        active_rects = [r for r in rects if not r.get("excluded")]
        if not active_rects:
            continue

        def _extract_one(r):
            return ImageCropper.extract_crop(
                original_img, r, scale_x, scale_y, auto_rotate=auto_rotate, bg_type=bg_type
            )

        if len(active_rects) > 1:
            futures = [ImageCropper._executor.submit(_extract_one, r) for r in active_rects]
            crops = [fut.result() for fut in futures]
        else:
            crops = [_extract_one(active_rects[0])]

        crop_idx = 0
        for cropped in crops:
            if cropped is None or cropped.size == 0:
                continue
            crop_idx += 1
            out_name = ImageCropper.format_crop_name(
                naming_template, filename, crop_idx, ext=ext_clean
            )
            all_cropped_items.append({
                "folder": name_prefix,
                "name": out_name,
                "img": cropped,
                "source_dir": source_dir
            })

    return all_cropped_items


def _export_entry_path(folder, name, flat=False):
    if flat:
        if name.startswith(f"{folder}_") or name.startswith(folder):
            return name
        return f"{folder}_{name}"
    return f"{folder}/{name}"


@app.route('/api/check_session', methods=['POST'])
def check_session():
    data = request.get_json() or {}
    sid = data.get("session_id")
    if not sid or not os.path.exists(os.path.join(UPLOAD_DIR, sid)):
        return jsonify({"valid": False})
    return jsonify({"valid": True})


@app.route('/api/get_file_preview', methods=['GET'])
def get_file_preview():
    session_id = request.args.get("session_id")
    file_id = request.args.get("file_id")
    if not session_id or not file_id:
        return jsonify({"error": "缺少参数"}), 400

    preview_path = os.path.join(UPLOAD_DIR, session_id, file_id, "preview.png")
    if not os.path.exists(preview_path):
        return jsonify({"error": "预览图不存在"}), 404

    return send_file(preview_path, mimetype='image/png')


@app.route('/api/export', methods=['POST'])
def export_crops():
    data = request.get_json() or {}
    session_id = data.get("session_id")
    files = data.get("files", [])
    export_type = data.get("export_type", "local")
    export_format = (data.get("format") or "jpg").lower().lstrip(".")
    naming_template = data.get("naming_template") or "{original}_{index:02d}"
    quality = int(data.get("quality", 100))
    flat = bool(data.get("flat", False))
    path_mode = data.get("path_mode", "subfolder")
    custom_path = data.get("custom_path", "")
    subfolder = data.get("subfolder", "output")

    if not session_id:
        return jsonify({"error": "缺少 session_id"}), 400

    all_cropped_items = _collect_cropped_items(
        session_id, files, naming_template=naming_template, ext=export_format
    )

    if not all_cropped_items:
        return jsonify({"error": "没有提取到任何裁剪后的图片，请调整裁剪参数。"}), 400

    encode_ext = f".{export_format}"
    encode_params = []
    if export_format in ["jpg", "jpeg"]:
        encode_params = [cv2.IMWRITE_JPEG_QUALITY, quality]
    elif export_format == "png":
        encode_params = [cv2.IMWRITE_PNG_COMPRESSION, 1]

    def _encode_item(item):
        ok, buf = cv2.imencode(encode_ext, item["img"], encode_params)
        return (item, buf.tobytes() if ok else None)

    # 供前端按文件逐步拉取并本地打包
    if export_type == "images":
        if len(all_cropped_items) > 1:
            encoded = [f.result() for f in [ImageCropper._executor.submit(_encode_item, it) for it in all_cropped_items]]
        else:
            encoded = [_encode_item(all_cropped_items[0])]

        images = []
        for item, raw in encoded:
            if raw is None:
                continue
            folder = item["folder"]
            name = item["name"]
            images.append({
                "folder": folder,
                "name": name,
                "path": _export_entry_path(folder, name, flat=flat),
                "data": base64.b64encode(raw).decode('ascii'),
            })
        return jsonify({
            "images": images,
            "count": len(images),
        })

    if export_type == "zip":
        if len(all_cropped_items) > 1:
            encoded = [f.result() for f in [ImageCropper._executor.submit(_encode_item, it) for it in all_cropped_items]]
        else:
            encoded = [_encode_item(all_cropped_items[0])]

        # JPEG/PNG 已自带压缩，使用 ZIP_STORED 避免重复 DEFLATE 消耗 CPU
        zip_comp = zipfile.ZIP_STORED if export_format in ("jpg", "jpeg", "png", "webp") else zipfile.ZIP_DEFLATED
        zip_buffer = BytesIO()
        with zipfile.ZipFile(zip_buffer, 'w', zip_comp) as zf:
            for item, raw in encoded:
                if raw is not None:
                    zf.writestr(_export_entry_path(item["folder"], item["name"], flat=flat), raw)
        zip_bytes = zip_buffer.getvalue()
        return send_file(
            BytesIO(zip_bytes),
            mimetype='application/zip',
            as_attachment=False,
            download_name=f'cropped_batch_{export_format}.zip',
        )

    if export_type == "local":
        sub = subfolder.strip().strip('"').strip("'") if (subfolder and subfolder.strip()) else "output"
        clean_custom = (custom_path or "").strip().strip('"').strip("'")
        written_dirs = set()
        write_tasks = []

        for item in all_cropped_items:
            folder = item["folder"]
            name = item["name"]
            item_source_dir = (item.get("source_dir") or "").strip().strip('"').strip("'")
            if item_source_dir:
                item_source_dir = os.path.abspath(os.path.normpath(item_source_dir))

            if clean_custom:
                base_dir = os.path.abspath(clean_custom)
            elif path_mode == "subfolder" and item_source_dir and os.path.isdir(item_source_dir):
                base_dir = os.path.abspath(os.path.join(item_source_dir, sub))
            else:
                return jsonify({
                    "error": "未检测到原图所在的本地文件夹，请在导出中指定保存切片的本机文件夹路径。"
                }), 400

            os.makedirs(base_dir, exist_ok=True)
            written_dirs.add(base_dir)

            rel_entry = _export_entry_path(folder, name, flat=flat)
            out_path = os.path.join(base_dir, rel_entry)
            os.makedirs(os.path.dirname(out_path), exist_ok=True)
            write_tasks.append((out_path, item["img"]))

        def _write_one(task):
            out_path, img = task
            return out_path, ImageCropper.imwrite(out_path, img, quality=quality)

        if len(write_tasks) > 1:
            results = [f.result() for f in [ImageCropper._executor.submit(_write_one, t) for t in write_tasks]]
        else:
            results = [_write_one(write_tasks[0])]

        for out_path, ok in results:
            if not ok:
                return jsonify({"error": f"写入失败: {out_path}"}), 500

        output_paths = sorted(list(written_dirs))
        display_path = output_paths[0] if len(output_paths) == 1 else (os.path.commonpath(output_paths) if len(output_paths) > 1 else "")
        if not display_path and output_paths:
            display_path = output_paths[0]

        return jsonify({
            "message": f"成功批量分割并导出 {len(all_cropped_items)} 张照片（{export_format.upper()} 格式）。",
            "local_path": display_path,
            "local_paths": output_paths,
            "count": len(all_cropped_items),
        })

    return jsonify({"error": "不支持的导出类型"}), 400


@app.route('/api/clear_session', methods=['POST'])
def clear_session():
    data = request.get_json() or {}
    sid = data.get("session_id")
    if not sid:
        return jsonify({"success": False, "error": "缺少 session_id"}), 400
    _PREVIEW_CACHE.clear_prefix(sid)
    _ORIGINAL_CACHE.clear_prefix(sid)
    session_path = os.path.join(UPLOAD_DIR, sid)
    if os.path.exists(session_path):
        shutil.rmtree(session_path, ignore_errors=True)
        return jsonify({"success": True, "message": "会话临时文件已清除"})
    return jsonify({"success": True, "message": "会话目录不存在或已被清理"})


@app.route('/api/cleanup', methods=['POST'])
def manual_cleanup():
    data = request.get_json() or {}
    max_age_hours = float(data.get("max_age_hours", 24))
    count, freed = cleanup_temp_uploads(max_age_hours=max_age_hours)
    freed_mb = round(freed / (1024 * 1024), 2)
    return jsonify({
        "success": True,
        "cleaned_count": count,
        "freed_mb": freed_mb,
        "message": f"已清理 {count} 个临时会话，释放 {freed_mb} MB 磁盘空间。"
    })


if __name__ == '__main__':
    import webbrowser
    import socket

    is_frozen = getattr(sys, 'frozen', False)

    def start_cleanup_daemon():
        count, freed = cleanup_temp_uploads(max_age_hours=24)
        if count > 0:
            print(f"  [清理] 已自动清理 {count} 个过期临时会话，释放 {freed / (1024 * 1024):.1f} MB 空间。")
        while True:
            time.sleep(3600)
            try:
                cleanup_temp_uploads(max_age_hours=24)
            except Exception:
                pass

    threading.Thread(target=start_cleanup_daemon, daemon=True).start()

    import tempfile

    def should_open_browser():
        if is_frozen:
            return True

        # Werkzeug 热重载器环境下：
        # 父进程 (WERKZEUG_RUN_MAIN 为空) 仅作文件监控，不提供服务，跳过
        # 子进程 (WERKZEUG_RUN_MAIN == 'true') 为实际 Web 服务进程
        if os.environ.get('WERKZEUG_RUN_MAIN') == 'true':
            ppid = os.getppid()
            flag_dir = os.path.join(tempfile.gettempdir(), "autocropper_runtime")
            try:
                os.makedirs(flag_dir, exist_ok=True)
                flag_file = os.path.join(flag_dir, f"browser_opened_{ppid}.flag")
                if os.path.exists(flag_file):
                    print("  [热重载] 代码已重新载入，已保持现有工作台窗口，无需重复打开。")
                    return False
                with open(flag_file, 'w', encoding='utf-8') as f:
                    f.write(str(os.getpid()))
                return True
            except Exception:
                return True
        elif 'WERKZEUG_RUN_MAIN' in os.environ:
            return False
        else:
            return True

    def open_browser(host='127.0.0.1', port=5000, max_wait=6.0):
        if not should_open_browser():
            return
        start_time = time.time()
        while time.time() - start_time < max_wait:
            try:
                with socket.create_connection((host, port), timeout=0.04):
                    break
            except (OSError, ConnectionRefusedError):
                time.sleep(0.02)
        try:
            webbrowser.open(f'http://{host}:{port}')
        except Exception:
            pass

    threading.Thread(target=open_browser, daemon=True).start()

    if is_frozen:
        from waitress import serve
        print("\n============================================================")
        print("  AutoCropper 智能扫描分图工具 已启动")
        print("  服务地址: http://127.0.0.1:5000")
        print("  关闭此窗口即可退出程序")
        print("============================================================\n")
        serve(app, host='127.0.0.1', port=5000, threads=8)
    else:
        app.run(host='127.0.0.1', port=5000, debug=True)

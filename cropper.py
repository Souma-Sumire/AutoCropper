import os
import sys
import math
import threading
from concurrent.futures import ThreadPoolExecutor
import cv2
import numpy as np


def get_resource_path(relative_path):
    """获取资源绝对路径，兼容常规运行与 PyInstaller 打包环境"""
    if getattr(sys, 'frozen', False) and hasattr(sys, '_MEIPASS'):
        base_path = sys._MEIPASS
    else:
        base_path = os.path.dirname(os.path.abspath(__file__))
    return os.path.join(base_path, relative_path)


def _otsu_from_hist(hist):
    """在 256-bin 直方图上向量化计算 Otsu 阈值（O(256)，零像素拷贝）。"""
    total = float(hist.sum())
    if total <= 0:
        return 128
    bins = np.arange(256, dtype=np.float64)
    w_bg = np.cumsum(hist)
    w_fg = total - w_bg
    sum_total = float(np.dot(bins, hist))
    sum_bg = np.cumsum(bins * hist)

    valid = (w_bg > 0) & (w_fg > 0)
    if not np.any(valid):
        return 128
    mean_bg = np.zeros(256, dtype=np.float64)
    mean_fg = np.zeros(256, dtype=np.float64)
    mean_bg[valid] = sum_bg[valid] / w_bg[valid]
    mean_fg[valid] = (sum_total - sum_bg[valid]) / w_fg[valid]
    between = w_bg * w_fg * (mean_bg - mean_fg) ** 2
    return int(np.argmax(between))


class ImageCropper:
    _face_detector = None
    _face_detector_failed = False
    _orient_v2_session = None
    _orient_v2_failed = False
    _orient_v2_lock = threading.Lock()
    _tls = threading.local()
    _executor = ThreadPoolExecutor(max_workers=min(8, max(2, (os.cpu_count() or 4))))

    @classmethod
    def get_orient_v2_session(cls):
        """加载 98.82% 精度的 4 分类朝向 ONNX 模型（存在且安装 onnxruntime 时启用）。"""
        if cls._orient_v2_failed:
            return None
        if cls._orient_v2_session is not None:
            return cls._orient_v2_session
        with cls._orient_v2_lock:
            if cls._orient_v2_session is not None:
                return cls._orient_v2_session
            model_path = get_resource_path(os.path.join("models", "orientation_v2.onnx"))
            if not os.path.isfile(model_path):
                cls._orient_v2_failed = True
                return None
            try:
                import onnxruntime as ort
                providers = ["DmlExecutionProvider", "CUDAExecutionProvider", "CPUExecutionProvider"]
                avail = ort.get_available_providers()
                use_p = [p for p in providers if p in avail] or ["CPUExecutionProvider"]
                cls._orient_v2_session = ort.InferenceSession(model_path, providers=use_p)
                return cls._orient_v2_session
            except Exception:
                cls._orient_v2_failed = True
                return None

    @classmethod
    def get_face_detector(cls):
        """获取当前线程专属的 YuNet 人脸检测器实例，避免多线程竞争。"""
        if cls._face_detector_failed:
            return None
        det = getattr(cls._tls, "face_detector", None)
        if det is not None:
            return det
        model_path = get_resource_path(os.path.join("models", "face_detection_yunet.onnx"))
        if os.path.exists(model_path) and hasattr(cv2, "FaceDetectorYN_create"):
            try:
                det = cv2.FaceDetectorYN_create(
                    model_path, "", (320, 320), score_threshold=0.48, nms_threshold=0.3
                )
                cls._tls.face_detector = det
                if cls._face_detector is None:
                    cls._face_detector = det
                return det
            except Exception:
                cls._face_detector_failed = True
                return None
        cls._face_detector_failed = True
        return None

    @staticmethod
    def resize_to_limit(image, max_height=1600):
        h, w = image.shape[:2]
        if h > max_height:
            scale = max_height / h
            new_w = max(1, int(w * scale))
            return cv2.resize(image, (new_w, max_height), interpolation=cv2.INTER_AREA), scale
        return image.copy(), 1.0

    @staticmethod
    def estimate_best_threshold(image_gray, bg_type="light"):
        """结合直方图 Otsu 与四边背景峰建模快速估算最佳二值化阈值，既抗纯白盖板反光又保留亮天空与浅色照片。"""
        blurred = cv2.GaussianBlur(image_gray, (5, 5), 0)
        hist = cv2.calcHist([blurred], [0], None, [256], [0, 256]).ravel().astype(np.float64)
        h, w = blurred.shape[:2]
        band = max(2, min(16, min(h, w) // 30))
        border = np.concatenate([
            blurred[:band, :].ravel(),
            blurred[h - band:, :].ravel(),
            blurred[:, :band].ravel(),
            blurred[:, w - band:].ravel(),
        ])

        if bg_type == "light":
            # 在高亮区找背景主峰（先优先 [180..248] 避开纯白过曝尖峰，占比不足则看全区间）
            bg_slice = hist[180:249]
            if bg_slice.sum() > hist.sum() * 0.05:
                bg_peak = 180 + int(np.argmax(bg_slice))
            else:
                bg_peak = 180 + int(np.argmax(hist[180:]))

            trimmed = hist.copy()
            trimmed[242:] = 0.0
            base_otsu = _otsu_from_hist(trimmed) if trimmed.sum() > 100 else _otsu_from_hist(hist)
            boosted = round(base_otsu * 1.12)

            # 若四边存在均匀浅色扫描底板，将阈值贴合至背景峰安全下沿，保留亮天空与低对比度老照片
            b_cut = np.percentile(border, 50)
            bg_samples = border[border >= b_cut]
            bg_med = float(np.median(bg_samples)) if bg_samples.size else float(bg_peak)
            bg_std = float(np.std(bg_samples)) if bg_samples.size else 20.0
            if bg_med >= 200.0 and bg_std <= 12.0:
                ref_bg = min(float(bg_peak), bg_med) if bg_peak >= 200 else bg_med
                margin = max(14.0, bg_std * 3.8 + 8.0)
                safe_thresh = int(round(ref_bg - margin))
                return int(max(60, min(232, max(boosted, safe_thresh))))

            upper = max(190, min(230, bg_peak - 12))
            return int(max(60, min(upper, boosted)))

        # 暗色背景：在低亮度区寻找背景峰并保留安全下限
        bg_slice = hist[:80]
        bg_peak = int(np.argmax(bg_slice)) if bg_slice.sum() > 0 else 15
        otsu_val = _otsu_from_hist(hist)
        lower = min(120, max(20, bg_peak + 12))
        return int(max(lower, min(220, otsu_val)))

    @staticmethod
    def _build_color_foreground_mask(image_bgr, bg_type="light"):
        """基于 Lab 背景色度建模提取显著彩色前景掩模（高分辨率防窄缝粘连，且不对微弱泛黄白边误触发）。"""
        h, w = image_bgr.shape[:2]
        if h < 16 or w < 16:
            return None
        # 保留较高分辨率（最长边 <=800px），防止窄缝在低分辨率下被糊死导致多图粘连
        max_dim = max(h, w)
        if max_dim > 800:
            scale = 800.0 / max_dim
            small = cv2.resize(
                image_bgr,
                (max(16, int(w * scale)), max(16, int(h * scale))),
                interpolation=cv2.INTER_AREA,
            )
        else:
            small = image_bgr

        lab = cv2.cvtColor(small, cv2.COLOR_BGR2Lab)
        sh, sw = lab.shape[:2]
        band = max(2, min(10, min(sh, sw) // 35))

        border_pixels = np.concatenate([
            lab[:band, ::2].reshape(-1, 3),
            lab[sh - band:, ::2].reshape(-1, 3),
            lab[:, :band:2].reshape(-1, 3),
            lab[:, sw - band::2].reshape(-1, 3),
        ], axis=0)
        if border_pixels.shape[0] < 16:
            return None

        L_border = border_pixels[:, 0]
        if bg_type == "light":
            cutoff = np.percentile(L_border, 60)
            bg_samples = border_pixels[L_border >= cutoff]
        else:
            cutoff = np.percentile(L_border, 40)
            bg_samples = border_pixels[L_border <= cutoff]

        if bg_samples.shape[0] < 8:
            bg_samples = border_pixels

        bg_L = int(round(float(np.median(bg_samples[:, 0]))))
        bg_a = int(round(float(np.median(bg_samples[:, 1]))))
        bg_b = int(round(float(np.median(bg_samples[:, 2]))))

        chroma_dev = np.abs(bg_samples[:, 1].astype(np.int16) - bg_a) + np.abs(bg_samples[:, 2].astype(np.int16) - bg_b)
        bg_chroma_noise = float(np.percentile(chroma_dev, 95))
        # 收紧色度阈值，仅保留真正有明显色彩（如蓝天/彩色物体）的区域，避免泛黄黑白照白边粘连
        chroma_thresh = max(18, int(round(bg_chroma_noise * 3.2 + 12)))

        L_ch, a_ch, b_ch = cv2.split(lab)
        da = cv2.absdiff(a_ch, bg_a)
        db = cv2.absdiff(b_ch, bg_b)
        chroma_dist = cv2.add(da, db)

        if bg_type == "light":
            strong_chroma = (chroma_dist >= chroma_thresh) & (L_ch <= min(255, bg_L + 4))
            mid_chroma = (chroma_dist >= max(14, chroma_thresh - 4)) & (L_ch <= max(0, bg_L - 8))
        else:
            strong_chroma = (chroma_dist >= chroma_thresh) & (L_ch >= max(0, bg_L - 4))
            mid_chroma = (chroma_dist >= max(14, chroma_thresh - 4)) & (L_ch >= min(255, bg_L + 8))

        mask_u8 = np.where(strong_chroma | mid_chroma, np.uint8(255), np.uint8(0))
        if max_dim > 800:
            mask_u8 = cv2.resize(mask_u8, (w, h), interpolation=cv2.INTER_NEAREST)
        return mask_u8

    @staticmethod
    def process_preview(image_gray, blur_kernel, threshold_val, bg_type, threshold_mode="fixed", morph_size=0, image_bgr=None):
        """
        预处理预览图像并生成二值化掩模。
        threshold_mode:
            - 'fixed': 固定阈值
            - 'otsu': Otsu 自动全局阈值（结合 Lab 背景色度建模，抗浅色天空裁切与底纸干扰）
            - 'adaptive': 自适应局部高斯阈值
        morph_size:
            形态学平滑核大小 (0 为使用默认滤波)
        """
        if blur_kernel % 2 == 0 or blur_kernel <= 0:
            blur_kernel = max(3, blur_kernel | 1)

        blurred = cv2.GaussianBlur(image_gray, (blur_kernel, blur_kernel), 0)
        thresh_type = cv2.THRESH_BINARY_INV if bg_type == "light" else cv2.THRESH_BINARY

        if threshold_mode == "otsu":
            clamped_thresh = ImageCropper.estimate_best_threshold(image_gray, bg_type=bg_type)
            _, thresh = cv2.threshold(blurred, clamped_thresh, 255, thresh_type)
            if image_bgr is not None and image_bgr.ndim == 3:
                color_mask = ImageCropper._build_color_foreground_mask(image_bgr, bg_type=bg_type)
                if color_mask is not None:
                    cv2.bitwise_or(thresh, color_mask, dst=thresh)
        elif threshold_mode == "adaptive":
            h_img, w_img = blurred.shape[:2]
            block_size = max(25, (int(min(h_img, w_img) // 20) | 1))
            c_val = 6
            raw_thresh = cv2.adaptiveThreshold(
                blurred, 255, cv2.ADAPTIVE_THRESH_GAUSSIAN_C, thresh_type, block_size, c_val
            )
            k_close = cv2.getStructuringElement(cv2.MORPH_RECT, (11, 11))
            closed = cv2.morphologyEx(raw_thresh, cv2.MORPH_CLOSE, k_close)
            cnts, _ = cv2.findContours(closed, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
            thresh = np.zeros_like(closed)
            min_fill_area = (w_img * h_img) * 0.001
            for c in cnts:
                if cv2.contourArea(c) >= min_fill_area:
                    cv2.drawContours(thresh, [c], -1, 255, thickness=-1)
                else:
                    cv2.drawContours(thresh, [c], -1, 255, thickness=1)
        else:
            _, thresh = cv2.threshold(blurred, threshold_val, 255, thresh_type)

        # 默认消除细小斜条纹与纸纹噪点；默认闭运算核不放大，避免紧贴照片间窄缝被桥接粘连
        active_morph = max(3, morph_size) if morph_size else 3
        k_open = cv2.getStructuringElement(cv2.MORPH_RECT, (active_morph, active_morph))
        thresh = cv2.morphologyEx(thresh, cv2.MORPH_OPEN, k_open)
        close_size = (active_morph + 2) if morph_size else 3
        k_close = cv2.getStructuringElement(cv2.MORPH_RECT, (close_size, close_size))
        thresh = cv2.morphologyEx(thresh, cv2.MORPH_CLOSE, k_close)

        return blurred, thresh

    @staticmethod
    def _sort_rects_reading_order(rects):
        """按视觉行聚类（从上到下、行内从左到右）排序，避免同排照片轻微高低差导致乱序。"""
        if len(rects) <= 1:
            return rects
        by_y = sorted(rects, key=lambda r: (r["y"] + r["h"] * 0.5, r["x"]))
        rows = []
        for r in by_y:
            r_top, r_bot = r["y"], r["y"] + r["h"]
            placed = False
            for row in rows:
                ref = row[0]
                ref_top, ref_bot = ref["y"], ref["y"] + ref["h"]
                overlap = min(r_bot, ref_bot) - max(r_top, ref_top)
                min_h = max(1, min(r["h"], ref["h"]))
                if overlap >= 0.4 * min_h:
                    row.append(r)
                    placed = True
                    break
            if not placed:
                rows.append([r])
        rows.sort(key=lambda row: min(r["y"] for r in row))
        ordered = []
        for row in rows:
            row.sort(key=lambda r: r["x"])
            ordered.extend(row)
        return ordered

    @staticmethod
    def _suppress_contained_rects(rects):
        """剔除被更大选框高度包含（>=85%）的冗余子框。"""
        if len(rects) <= 1:
            return rects
        # 按面积从大到小排序
        indexed = sorted(rects, key=lambda r: r["w"] * r["h"], reverse=True)
        kept = []
        for cand in indexed:
            cx1, cy1 = cand["x"], cand["y"]
            cx2, cy2 = cx1 + cand["w"], cy1 + cand["h"]
            c_area = max(1, cand["w"] * cand["h"])
            is_contained = False
            for big in kept:
                bx1, by1 = big["x"], big["y"]
                bx2, by2 = bx1 + big["w"], by1 + big["h"]
                ix1, iy1 = max(cx1, bx1), max(cy1, by1)
                ix2, iy2 = min(cx2, bx2), min(cy2, by2)
                if ix2 > ix1 and iy2 > iy1:
                    inter = (ix2 - ix1) * (iy2 - iy1)
                    if inter / c_area >= 0.85:
                        is_contained = True
                        break
            if not is_contained:
                kept.append(cand)
        return kept

    @staticmethod
    def _try_split_merged_contour(thresh_img, contour, min_contour_area, depth=0):
        """
        对疑似粘连的低实心度/异常细长轮廓，尝试按水平或垂直投影的窄颈部谷值切分。
        仅在切分后两侧子轮廓均达标且平均矩形度显著提升时采纳，防止把单张正常照片误切。
        """
        if depth >= 3:
            return [contour]
        x, y, bw, bh = cv2.boundingRect(contour)
        if bw < 60 or bh < 60:
            return [contour]

        roi = np.zeros((bh, bw), dtype=np.uint8)
        shifted = contour - np.array([[[x, y]]], dtype=contour.dtype)
        cv2.drawContours(roi, [shifted], -1, 255, thickness=-1)

        orig_rect = cv2.minAreaRect(contour)
        orig_solidity = cv2.contourArea(contour) / max(1.0, orig_rect[1][0] * orig_rect[1][1])

        best_cut = None  # (score_gain, axis, pos)
        for axis in (0, 1):
            # axis=0: 水平切线（沿 y 找行宽谷值）；axis=1: 垂直切线（沿 x 找列高谷值）
            proj = (roi > 0).sum(axis=1 if axis == 0 else 0).astype(np.float32)
            length = proj.shape[0]
            if length < 60:
                continue
            margin = max(16, int(length * 0.14))
            if length - 2 * margin <= 4:
                continue
            mid_proj = proj[margin:length - margin]
            min_idx = int(np.argmin(mid_proj))
            valley = float(mid_proj[min_idx])
            pos = margin + min_idx

            left_peak = float(np.max(proj[:pos])) if pos > 0 else 0.0
            right_peak = float(np.max(proj[pos + 1:])) if pos + 1 < length else 0.0
            side_min_peak = min(left_peak, right_peak)
            if side_min_peak <= 0:
                continue
            valley_ratio = valley / side_min_peak

            # 仅在存在明显窄颈部（谷值 < 两侧较矮峰值的 25%）时尝试切分
            if valley_ratio <= 0.25:
                score = 1.0 - valley_ratio
                if best_cut is None or score > best_cut[0]:
                    best_cut = (score, axis, pos)

        if best_cut is None:
            return [contour]

        _, axis, pos = best_cut
        cut_roi = roi.copy()
        if axis == 0:
            cut_roi[max(0, pos - 1):min(bh, pos + 2), :] = 0
        else:
            cut_roi[:, max(0, pos - 1):min(bw, pos + 2)] = 0

        sub_cnts, _ = cv2.findContours(cut_roi, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        valid_subs = [sc for sc in sub_cnts if cv2.contourArea(sc) >= min_contour_area]
        if len(valid_subs) < 2:
            return [contour]

        # 校验切分后各子块的平均矩形度是否明显优于原粘连轮廓
        sub_solidities = []
        for sc in valid_subs:
            sr = cv2.minAreaRect(sc)
            sub_solidities.append(cv2.contourArea(sc) / max(1.0, sr[1][0] * sr[1][1]))
        mean_sub_solidity = sum(sub_solidities) / len(sub_solidities)
        if mean_sub_solidity < orig_solidity + 0.04 and orig_solidity >= 0.78:
            return [contour]

        result = []
        offset = np.array([[[x, y]]], dtype=contour.dtype)
        for sc in valid_subs:
            sc_global = sc + offset
            # 若子轮廓仍疑似粘连，递归尝试切分
            sr = cv2.minAreaRect(sc_global)
            sa = cv2.contourArea(sc_global)
            s_sol = sa / max(1.0, sr[1][0] * sr[1][1])
            s_ar = max(sr[1][0], sr[1][1]) / max(1.0, min(sr[1][0], sr[1][1]))
            if s_sol < 0.80 or s_ar > 2.1:
                result.extend(ImageCropper._try_split_merged_contour(thresh_img, sc_global, min_contour_area, depth + 1))
            else:
                result.append(sc_global)
        return result

    @staticmethod
    def _split_by_core_seeds(roi_mask, roi_gray, core_thresh, bg_type, min_contour_area, depth=0, allow_l1_fallback=False):
        """
        双阈值核心间隙直切拆粘连：
        用更严阈值 core_thresh 提取独立主体核心，若分离出 >=2 个核心，则在核心之间的水平/垂直间隙中
        寻找最接近白边/背景的直切线将 roi_mask 笔直切开（零 Voronoi 斜角，极速且保留完整白边）。
        """
        if depth >= 4:
            return None
        bh, bw = roi_mask.shape[:2]
        if bh < 60 or bw < 60:
            return None

        thresh_type = cv2.THRESH_BINARY_INV if bg_type == "light" else cv2.THRESH_BINARY
        _, core = cv2.threshold(roi_gray, core_thresh, 255, thresh_type)
        core = cv2.bitwise_and(core, roi_mask)
        k5 = cv2.getStructuringElement(cv2.MORPH_RECT, (5, 5))
        core = cv2.morphologyEx(core, cv2.MORPH_OPEN, k5)

        seed_cnts, _ = cv2.findContours(core, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        min_seed_area = max(min_contour_area * 0.65, 1600.0)
        seeds = []
        seed_cnts_kept = []
        for sc in seed_cnts:
            sa = cv2.contourArea(sc)
            if sa < min_seed_area:
                continue
            sx, sy, sw, sh = cv2.boundingRect(sc)
            if sw < 40 or sh < 40:
                continue
            seeds.append((sx, sy, sw, sh, sa))
            seed_cnts_kept.append(sc)

        if len(seeds) < 2 or len(seeds) > 20:
            return None

        # 在水平（沿 y）与垂直（沿 x）方向寻找穿过最少核心且最靠近亮白边/背景的直切线
        core_fg = (core > 0)
        best_cut = None  # (score, axis, pos)
        for axis in (0, 1):
            length = bh if axis == 0 else bw
            margin = max(20, int(length * 0.08))
            if length - 2 * margin <= 4:
                continue

            # 核心投影：谷值为 0 表示存在彻底分离核心的直通间隙
            core_proj = core_fg.sum(axis=1 if axis == 0 else 0)
            mid_core = core_proj[margin:length - margin]
            min_core = int(np.min(mid_core))
            other_dim = bw if axis == 0 else bh
            # 切线最多允许擦过极少量核心像素（< 6% 宽度）
            if min_core > max(4, int(other_dim * 0.06)):
                continue

            # 在所有接近最小核心穿越的位置中，挑选 roi_gray 最亮（light）或最暗（dark）的接缝线
            cand_indices = np.where(mid_core <= min_core + 2)[0] + margin
            # 确保切线两侧均存在至少一个核心种子
            valid_cands = []
            for pos in cand_indices:
                if axis == 0:
                    has_left = any((sy + sh * 0.5) < pos for _, sy, _, sh, _ in seeds)
                    has_right = any((sy + sh * 0.5) > pos for _, sy, _, sh, _ in seeds)
                else:
                    has_left = any((sx + sw * 0.5) < pos for sx, _, sw, _, _ in seeds)
                    has_right = any((sx + sw * 0.5) > pos for sx, _, sw, _, _ in seeds)
                if has_left and has_right:
                    valid_cands.append(int(pos))

            if not valid_cands:
                continue

            # 计算每条候选线在前景内的灰度均值（light 背景下越亮越可能是白边接缝）
            best_pos = valid_cands[len(valid_cands) // 2]
            best_line_score = -1e9
            for pos in valid_cands:
                if axis == 0:
                    line_mask = roi_mask[pos, :] > 0
                    line_vals = roi_gray[pos, line_mask]
                else:
                    line_mask = roi_mask[:, pos] > 0
                    line_vals = roi_gray[line_mask, pos]
                if line_vals.size == 0:
                    continue
                mean_v = float(np.mean(line_vals))
                # 偏好接缝处亮度接近白边且核心穿越为 0
                pen = float(core_proj[pos]) * 4.0
                s_val = (mean_v if bg_type == "light" else (255.0 - mean_v)) - pen
                if s_val > best_line_score:
                    best_line_score = s_val
                    best_pos = pos

            # 要求接缝线确实偏亮（light）或偏暗（dark），避免切穿正常照片画面
            if bg_type == "light" and (best_line_score + float(core_proj[best_pos]) * 4.0) < core_thresh - 10:
                continue
            if bg_type != "light" and (255.0 - (best_line_score + float(core_proj[best_pos]) * 4.0)) > core_thresh + 10:
                continue

            # 优先选择零核心穿越且接缝最明显的切线
            total_score = best_line_score - (0.0 if core_proj[best_pos] == 0 else 25.0)
            if best_cut is None or total_score > best_cut[0]:
                best_cut = (total_score, axis, best_pos)

        if best_cut is None:
            # 砖墙式错位拼贴无全局直通线时，仅对整页大块或明显 L 形粘连启用半分辨率 L1 归属兜底
            if allow_l1_fallback and depth == 0 and len(seeds) >= 2:
                ds = 0.5 if max(bw, bh) > 300 else 1.0
                sw_s = max(16, int(round(bw * ds)))
                sh_s = max(16, int(round(bh * ds)))
                roi_s = cv2.resize(roi_mask, (sw_s, sh_s), interpolation=cv2.INTER_NEAREST) if ds < 1.0 else roi_mask
                best_dist = np.full((sh_s, sw_s), np.inf, dtype=np.float32)
                labels = np.zeros((sh_s, sw_s), dtype=np.int32)
                for idx, sc in enumerate(seed_cnts_kept, 1):
                    sm = np.full((sh_s, sw_s), 255, dtype=np.uint8)
                    sc_s = np.int32(np.round(sc * ds)) if ds < 1.0 else sc
                    cv2.drawContours(sm, [sc_s], -1, 0, thickness=-1)
                    dist = cv2.distanceTransform(sm, cv2.DIST_L1, 3)
                    closer = dist < best_dist
                    best_dist[closer] = dist[closer]
                    labels[closer] = idx
                labels[roi_s == 0] = 0
                if ds < 1.0:
                    labels = cv2.resize(labels.astype(np.int32), (bw, bh), interpolation=cv2.INTER_NEAREST)
                split_cnts = []
                for idx in range(1, len(seed_cnts_kept) + 1):
                    part = np.where(labels == idx, np.uint8(255), np.uint8(0))
                    pcnts, _ = cv2.findContours(part, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
                    if pcnts:
                        biggest = max(pcnts, key=cv2.contourArea)
                        if cv2.contourArea(biggest) >= min_contour_area:
                            split_cnts.append(biggest)
                if len(split_cnts) >= 2:
                    return split_cnts
            return None

        _, axis, pos = best_cut
        cut_mask = roi_mask.copy()
        if axis == 0:
            cut_mask[max(0, pos - 1):min(bh, pos + 2), :] = 0
        else:
            cut_mask[:, max(0, pos - 1):min(bw, pos + 2)] = 0

        sub_cnts, _ = cv2.findContours(cut_mask, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        valid_subs = [sc for sc in sub_cnts if cv2.contourArea(sc) >= min_contour_area]
        if len(valid_subs) < 2:
            return None

        # 对拆出的每个子块递归检查是否仍包含多张照片
        final_cnts = []
        for sc in valid_subs:
            sx, sy, sw, sh = cv2.boundingRect(sc)
            sub_roi_mask = np.zeros((sh, sw), dtype=np.uint8)
            sub_off = np.array([[[sx, sy]]], dtype=sc.dtype)
            cv2.drawContours(sub_roi_mask, [sc - sub_off], -1, 255, thickness=-1)
            sub_roi_gray = roi_gray[sy:sy + sh, sx:sx + sw]
            deeper = ImageCropper._split_by_core_seeds(
                sub_roi_mask, sub_roi_gray, core_thresh, bg_type, min_contour_area, depth + 1
            )
            if deeper is not None:
                final_cnts.extend([dc + sub_off for dc in deeper])
            else:
                final_cnts.append(sc)
        return final_cnts

    @staticmethod
    def detect_rects(thresh_img, min_area_pct, max_area_pct, padding, image_gray=None, bg_type="light", used_threshold=None):
        h, w = thresh_img.shape[:2]
        total_area = float(w * h)
        min_contour_area = total_area * (min_area_pct / 100.0)
        max_contour_area = total_area * (max_area_pct / 100.0)

        raw_contours, _ = cv2.findContours(thresh_img, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)

        # 对疑似多图粘连的轮廓执行双阈值核心种子拆解 + 窄颈部自动拆分
        contours = []
        filtered_count = 0
        for c in raw_contours:
            c_area = cv2.contourArea(c)
            if c_area < min_contour_area or c_area > max_contour_area:
                filtered_count += 1
                continue

            r0 = cv2.minAreaRect(c)
            r0_w, r0_h = r0[1]
            r0_sol = c_area / max(1.0, r0_w * r0_h)
            r0_ar = max(r0_w, r0_h) / max(1.0, min(r0_w, r0_h))
            area_pct = (c_area / total_area) * 100.0

            is_suspect_merged = (
                c_area >= min_contour_area * 2.0
                and (r0_sol < 0.84 or r0_ar > 2.15 or area_pct > 25.0)
            )

            splitted = None
            if is_suspect_merged and image_gray is not None:
                bx, by, bw, bh = cv2.boundingRect(c)
                roi_mask = np.zeros((bh, bw), dtype=np.uint8)
                offset = np.array([[[bx, by]]], dtype=c.dtype)
                cv2.drawContours(roi_mask, [c - offset], -1, 255, thickness=-1)
                roi_gray = image_gray[by:by + bh, bx:bx + bw]
                base_th = int(used_threshold) if used_threshold is not None else ImageCropper.estimate_best_threshold(image_gray, bg_type)
                core_th = max(110, base_th - 30) if bg_type == "light" else min(160, base_th + 30)
                allow_l1 = (r0_sol < 0.78 or area_pct > 25.0)
                sub_local = ImageCropper._split_by_core_seeds(
                    roi_mask, roi_gray, core_th, bg_type, min_contour_area, allow_l1_fallback=allow_l1
                )
                if sub_local is not None:
                    splitted = [sc + offset for sc in sub_local]

            if splitted is not None:
                # 若拆出的子块仍有低实心度粘连，继续用窄颈部拆分兜底
                for sc in splitted:
                    sr = cv2.minAreaRect(sc)
                    sa = cv2.contourArea(sc)
                    s_sol = sa / max(1.0, sr[1][0] * sr[1][1])
                    s_ar = max(sr[1][0], sr[1][1]) / max(1.0, min(sr[1][0], sr[1][1]))
                    if (s_sol < 0.82 or s_ar > 2.0) and sa >= min_contour_area * 2.0:
                        contours.extend(ImageCropper._try_split_merged_contour(thresh_img, sc, min_contour_area))
                    else:
                        contours.append(sc)
            elif is_suspect_merged:
                contours.extend(ImageCropper._try_split_merged_contour(thresh_img, c, min_contour_area))
            else:
                contours.append(c)

        valid_rects = []

        for c in contours:
            contour_area = cv2.contourArea(c)
            if contour_area < min_contour_area or contour_area > max_contour_area:
                filtered_count += 1
                continue

            # 轻量多边形逼近消除纸边毛刺，提升倾斜角度拟合稳定性
            peri = cv2.arcLength(c, True)
            approx = cv2.approxPolyDP(c, 0.004 * peri, True) if peri > 0 else c
            fit_contour = approx if len(approx) >= 4 else c

            rect = cv2.minAreaRect(fit_contour)
            (cx, cy), (rw, rh), angle = rect
            rect_area = rw * rh

            # 核心约束 1: 实心度 (Solidity) 过滤，容许天空浅白部分及花边相框
            solidity = contour_area / max(1.0, rect_area)
            if solidity < 0.40:
                filtered_count += 1
                continue

            min_dim = max(1.0, min(rw, rh))
            aspect_ratio = max(rw, rh) / min_dim
            if aspect_ratio > 8.0:
                filtered_count += 1
                continue

            x, y, w_box, h_box = cv2.boundingRect(c)

            # 过滤紧贴扫描仪边缘的细长暗影条（高长宽比且极窄）
            touches_edge = (x <= 2 or y <= 2 or (x + w_box) >= w - 2 or (y + h_box) >= h - 2)
            if touches_edge and aspect_ratio > 6.5 and (min_dim / max(1.0, min(w, h)) < 0.025):
                filtered_count += 1
                continue

            # 微小角度抖动归正（< 0.5° 视为正交，减少导出旋转重采样模糊）
            norm_angle = angle % 90.0
            if norm_angle < 0.5 or norm_angle > 89.5:
                angle = round(angle / 90.0) * 90.0

            x_new = max(0, x - padding)
            y_new = max(0, y - padding)
            w_new = min(w - x_new, w_box + 2 * padding)
            h_new = min(h - y_new, h_box + 2 * padding)

            rw_padded = rw + 2 * padding
            rh_padded = rh + 2 * padding
            rect_padded = ((cx, cy), (rw_padded, rh_padded), angle)

            box_pts = cv2.boxPoints(rect_padded)
            box_pts = np.int32(np.round(box_pts)).tolist()

            valid_rects.append({
                "x": x_new,
                "y": y_new,
                "w": w_new,
                "h": h_new,
                "orient": 0,
                "excluded": False,
                "rotated": {
                    "cx": float(cx),
                    "cy": float(cy),
                    "w": float(rw_padded),
                    "h": float(rh_padded),
                    "angle": float(angle),
                    "points": box_pts
                }
            })

        before_nms = len(valid_rects)
        valid_rects = ImageCropper._suppress_contained_rects(valid_rects)
        filtered_count += (before_nms - len(valid_rects))
        valid_rects = ImageCropper._sort_rects_reading_order(valid_rects)
        return valid_rects, filtered_count

    @staticmethod
    def _compute_box_points(cx, cy, w, h, angle):
        rad = math.radians(angle)
        cos_a = math.cos(rad) * 0.5
        sin_a = math.sin(rad) * 0.5
        p0 = [cx - sin_a * h - cos_a * w, cy + cos_a * h - sin_a * w]
        p1 = [cx + sin_a * h - cos_a * w, cy - cos_a * h - sin_a * w]
        p2 = [2 * cx - p0[0], 2 * cy - p0[1]]
        p3 = [2 * cx - p1[0], 2 * cy - p1[1]]
        return [
            [int(round(p0[0])), int(round(p0[1]))],
            [int(round(p1[0])), int(round(p1[1]))],
            [int(round(p2[0])), int(round(p2[1]))],
            [int(round(p3[0])), int(round(p3[1]))]
        ]

    @classmethod
    def split_rect(cls, rect, direction="v"):
        """
        拆分一个粘连选框为两个子框。
        direction: 'v' 垂直拆分(左右分为两半) / 'h' 水平拆分(上下分为两半)
        """
        rot = rect.get("rotated")
        orient = rect.get("orient", 0)
        excluded = rect.get("excluded", False)

        if not rot:
            x, y, w, h = rect["x"], rect["y"], rect["w"], rect["h"]
            if direction == "h":
                h_half = h // 2
                r1 = {"x": x, "y": y, "w": w, "h": h_half, "orient": orient, "excluded": excluded}
                r2 = {"x": x, "y": y + h_half, "w": w, "h": h - h_half, "orient": orient, "excluded": excluded}
            else:
                w_half = w // 2
                r1 = {"x": x, "y": y, "w": w_half, "h": h, "orient": orient, "excluded": excluded}
                r2 = {"x": x + w_half, "y": y, "w": w - w_half, "h": h, "orient": orient, "excluded": excluded}
            return [r1, r2]

        cx, cy = rot["cx"], rot["cy"]
        w, h = rot["w"], rot["h"]
        angle = rot["angle"]
        rad = math.radians(angle)

        if direction == "h":
            dx = math.sin(rad) * (h / 4.0)
            dy = -math.cos(rad) * (h / 4.0)
            new_h = h / 2.0
            new_w = w
        else:
            dx = math.cos(rad) * (w / 4.0)
            dy = math.sin(rad) * (w / 4.0)
            new_w = w / 2.0
            new_h = h

        c1 = (cx - dx, cy - dy)
        c2 = (cx + dx, cy + dy)
        r1_pts = cls._compute_box_points(c1[0], c1[1], new_w, new_h, angle)
        r2_pts = cls._compute_box_points(c2[0], c2[1], new_w, new_h, angle)

        xs1 = [p[0] for p in r1_pts]
        ys1 = [p[1] for p in r1_pts]
        xs2 = [p[0] for p in r2_pts]
        ys2 = [p[1] for p in r2_pts]

        r1 = {
            "x": min(xs1), "y": min(ys1),
            "w": max(xs1) - min(xs1), "h": max(ys1) - min(ys1),
            "orient": orient, "excluded": excluded,
            "rotated": {
                "cx": c1[0], "cy": c1[1], "w": new_w, "h": new_h, "angle": angle, "points": r1_pts
            }
        }
        r2 = {
            "x": min(xs2), "y": min(ys2),
            "w": max(xs2) - min(xs2), "h": max(ys2) - min(ys2),
            "orient": orient, "excluded": excluded,
            "rotated": {
                "cx": c2[0], "cy": c2[1], "w": new_w, "h": new_h, "angle": angle, "points": r2_pts
            }
        }
        return [r1, r2]

    @classmethod
    def merge_rects(cls, rects):
        """将多个选框合并为一个统一的外接选框。"""
        if not rects:
            return None
        if len(rects) == 1:
            return rects[0]

        all_points = []
        for r in rects:
            rot = r.get("rotated")
            if rot and "points" in rot and rot["points"]:
                all_points.extend(rot["points"])
            else:
                x, y, w, h = r["x"], r["y"], r["w"], r["h"]
                all_points.extend([[x, y], [x + w, y], [x + w, y + h], [x, y + h]])

        pts_arr = np.array(all_points, dtype=np.float32)
        min_rect = cv2.minAreaRect(pts_arr)
        (cx, cy), (rw, rh), angle = min_rect
        box_pts = cv2.boxPoints(min_rect)
        box_pts_list = np.int32(np.round(box_pts)).tolist()

        x, y, w, h = cv2.boundingRect(np.int32(pts_arr))
        return {
            "x": int(x),
            "y": int(y),
            "w": int(w),
            "h": int(h),
            "orient": 0,
            "excluded": False,
            "rotated": {
                "cx": float(cx),
                "cy": float(cy),
                "w": float(rw),
                "h": float(rh),
                "angle": float(angle),
                "points": box_pts_list
            }
        }

    @classmethod
    def predict_orientation(cls, crop_bgr):
        """
        预判图像的正向朝向偏移 (0, 90, 180, 270)。
        先降采样至 <=320px 再旋转，结合 YuNet 五官几何校验与高置信度早停，大幅提速并提升精度。
        """
        if crop_bgr is None or crop_bgr.size == 0:
            return 0

        h, w = crop_bgr.shape[:2]
        if h < 16 or w < 16:
            return 0

        # 先缩放再旋转，避免对大图重复执行 cv2.rotate + cv2.resize
        max_dim = max(w, h)
        if max_dim > 240:
            scale = 240.0 / max_dim
            base_small = cv2.resize(
                crop_bgr,
                (max(16, int(round(w * scale))), max(16, int(round(h * scale)))),
                interpolation=cv2.INTER_AREA,
            )
        else:
            base_small = crop_bgr

        detector = cls.get_face_detector()
        if detector is not None:
            # 优先探测 0° 和 180°（扫描照片最常见），高置信正立人脸直接早停
            angles = (0, 180, 90, 270)
            face_scores = {0: 0.0, 90: 0.0, 180: 0.0, 270: 0.0}

            for deg in angles:
                if deg == 0:
                    inp = base_small
                elif deg == 90:
                    inp = cv2.rotate(base_small, cv2.ROTATE_90_CLOCKWISE)
                elif deg == 180:
                    inp = cv2.rotate(base_small, cv2.ROTATE_180)
                else:
                    inp = cv2.rotate(base_small, cv2.ROTATE_90_COUNTERCLOCKWISE)

                ih, iw = inp.shape[:2]
                detector.setInputSize((iw, ih))
                try:
                    _, faces = detector.detect(inp)
                except Exception:
                    continue

                if faces is None or len(faces) == 0:
                    continue

                strong_upright = False
                for f in faces:
                    score = float(f[-1])
                    r_eye_x, r_eye_y = float(f[4]), float(f[5])
                    l_eye_x, l_eye_y = float(f[6]), float(f[7])
                    nose_y = float(f[9])
                    mouth_y = (float(f[11]) + float(f[13])) * 0.5
                    eye_mid_y = (r_eye_y + l_eye_y) * 0.5
                    eye_dx = abs(l_eye_x - r_eye_x)
                    eye_dy = abs(l_eye_y - r_eye_y)
                    eyes_level = eye_dy <= (eye_dx * 0.5 + 2.5)

                    if eyes_level and eye_mid_y < nose_y < mouth_y:
                        # 完整正立五官几何：高权重加分
                        face_scores[deg] += score + 1.2
                        if score >= 0.72:
                            strong_upright = True
                    elif eyes_level and mouth_y < nose_y < eye_mid_y:
                        # 明确倒立五官：给对面 180° 投票
                        face_scores[(deg + 180) % 360] += score + 0.6
                    elif mouth_y > eye_mid_y:
                        face_scores[deg] += score + 0.4
                    else:
                        face_scores[deg] += score * 0.5

                # 检测到高置信正立人脸直接早停，4 次推理降为 1 次
                if strong_upright and face_scores[deg] >= 1.9:
                    return deg

            best_deg, best_score = max(face_scores.items(), key=lambda item: item[1])
            if best_score >= 1.0:
                return best_deg

        # 无人脸时在小图上做快速上下光照/天空启发式判定
        gray = cv2.cvtColor(base_small, cv2.COLOR_BGR2GRAY)
        sh = gray.shape[0]
        half = sh // 2
        if half > 0:
            mean_top = float(np.mean(gray[:half, :]))
            mean_bottom = float(np.mean(gray[half:, :]))
            if mean_bottom - mean_top > 45.0:
                return 180

        return 0

    @classmethod
    def predict_orientations_batch(cls, crops):
        """批量预测裁剪图朝向：优先使用 98.82% 精度 orientation_v2 ONNX 一次批推理，不可用时回退并发 YuNet。"""
        if not crops:
            return []
        # 若调用方/测试对 predict_orientation 做了 monkeypatch，则走单张并发路径保持行为一致
        orig_func = ImageCropper.__dict__.get("predict_orientation")
        is_patched = (cls.__dict__.get("predict_orientation") is not orig_func) or not isinstance(orig_func, classmethod)
        if not is_patched:
            sess = cls.get_orient_v2_session()
            if sess is not None:
                try:
                    valid_idx = []
                    tensors = []
                    for i, c in enumerate(crops):
                        if c is None or c.size == 0 or c.shape[0] < 16 or c.shape[1] < 16:
                            continue
                        rgb = cv2.cvtColor(c, cv2.COLOR_BGR2RGB)
                        resized = cv2.resize(rgb, (384, 384), interpolation=cv2.INTER_AREA).astype(np.float32) * (1.0 / 255.0)
                        tensors.append(np.transpose(resized, (2, 0, 1)))
                        valid_idx.append(i)
                    out_degs = [0] * len(crops)
                    if tensors:
                        batch = np.stack(tensors, axis=0)
                        mean = np.array([0.485, 0.456, 0.406], dtype=np.float32).reshape(1, 3, 1, 1)
                        std = np.array([0.229, 0.224, 0.225], dtype=np.float32).reshape(1, 3, 1, 1)
                        batch = (batch - mean) / std
                        in_name = sess.get_inputs()[0].name
                        logits = sess.run(None, {in_name: batch})[0]
                        cls_to_deg = (0, 90, 180, 270)
                        preds = np.argmax(logits, axis=1)
                        for idx_pos, pred_cls in zip(valid_idx, preds):
                            out_degs[idx_pos] = cls_to_deg[int(pred_cls)]
                    return out_degs
                except Exception:
                    pass
        if len(crops) == 1:
            return [cls.predict_orientation(crops[0])]
        futures = [cls._executor.submit(cls.predict_orientation, c) for c in crops]
        return [f.result() for f in futures]

    @staticmethod
    def extract_crop(original_img, rect, scale_x, scale_y, auto_rotate=True, bg_type="light", fast=False):
        """按预览坐标从原图提取裁剪图。近零角度直接零插值切片，倾斜时仅对紧凑 ROI 做仿射变换。"""
        orig_h, orig_w = original_img.shape[:2]
        rotated_info = rect.get("rotated")

        if auto_rotate and rotated_info:
            cx = rotated_info["cx"] * scale_x
            cy = rotated_info["cy"] * scale_y
            rw = rotated_info["w"] * scale_x
            rh = rotated_info["h"] * scale_y
            angle = float(rotated_info["angle"])

            # 仅纠正 [-45°, 45°] 内的倾斜，绝不强行将竖版照片放倒旋转 90°
            if angle > 45.0:
                angle = angle - 90.0
                rw, rh = rh, rw
            elif angle < -45.0:
                angle = angle + 90.0
                rw, rh = rh, rw

            out_w = max(1, int(round(rw)))
            out_h = max(1, int(round(rh)))

            # 快速零插值通道：旋转角接近 0°/90°/180°/270°（偏差 < 0.25°）直接切片+正交旋转
            norm_a = angle % 360.0
            nearest_90 = round(norm_a / 90.0) * 90.0
            if abs(norm_a - nearest_90) < 0.25:
                k90 = int(nearest_90) % 360
                # k90 为 90/270 时原图上的宽和高与输出互换
                src_w, src_h = (out_h, out_w) if k90 in (90, 270) else (out_w, out_h)
                x0 = int(round(cx - src_w * 0.5))
                y0 = int(round(cy - src_h * 0.5))
                x1, y1 = x0 + src_w, y0 + src_h
                if x0 >= 0 and y0 >= 0 and x1 <= orig_w and y1 <= orig_h:
                    cropped = original_img[y0:y1, x0:x1]
                    if k90 == 90:
                        cropped = cv2.rotate(cropped, cv2.ROTATE_90_COUNTERCLOCKWISE)
                    elif k90 == 180:
                        cropped = cv2.rotate(cropped, cv2.ROTATE_180)
                    elif k90 == 270:
                        cropped = cv2.rotate(cropped, cv2.ROTATE_90_CLOCKWISE)
                else:
                    cropped = None
            else:
                cropped = None

            if cropped is None:
                # 仅对包围旋转框的紧凑 ROI 子图做 warpAffine，提升大图缓存命中率
                rad = math.radians(angle)
                cos_a = abs(math.cos(rad))
                sin_a = abs(math.sin(rad))
                half_bw = (out_w * cos_a + out_h * sin_a) * 0.5 + 4.0
                half_bh = (out_w * sin_a + out_h * cos_a) * 0.5 + 4.0

                roi_x0 = max(0, int(math.floor(cx - half_bw)))
                roi_y0 = max(0, int(math.floor(cy - half_bh)))
                roi_x1 = min(orig_w, int(math.ceil(cx + half_bw)))
                roi_y1 = min(orig_h, int(math.ceil(cy + half_bh)))

                if roi_x1 <= roi_x0 or roi_y1 <= roi_y0:
                    return None

                roi = original_img[roi_y0:roi_y1, roi_x0:roi_x1]
                local_cx = cx - roi_x0
                local_cy = cy - roi_y0

                M = cv2.getRotationMatrix2D((local_cx, local_cy), angle, 1.0)
                M[0, 2] += (out_w / 2.0) - local_cx
                M[1, 2] += (out_h / 2.0) - local_cy

                bg_color = (255, 255, 255) if bg_type == "light" else (0, 0, 0)
                interp = cv2.INTER_LINEAR if fast else cv2.INTER_CUBIC
                cropped = cv2.warpAffine(
                    roi,
                    M,
                    (out_w, out_h),
                    flags=interp,
                    borderMode=cv2.BORDER_CONSTANT,
                    borderValue=bg_color,
                )
        else:
            rx = int(rect["x"] * scale_x)
            ry = int(rect["y"] * scale_y)
            rw = int(rect["w"] * scale_x)
            rh = int(rect["h"] * scale_y)

            rx_clamped = max(0, rx)
            ry_clamped = max(0, ry)
            rw_clamped = min(orig_w - rx_clamped, rw)
            rh_clamped = min(orig_h - ry_clamped, rh)

            if rw_clamped <= 0 or rh_clamped <= 0:
                return None
            cropped = original_img[ry_clamped:ry_clamped + rh_clamped, rx_clamped:rx_clamped + rw_clamped]

        orient = int(rect.get("orient", 0) or 0) % 360
        if rect.get("flip180") and orient == 0:
            orient = 180
        if orient == 90:
            cropped = cv2.rotate(cropped, cv2.ROTATE_90_CLOCKWISE)
        elif orient == 180:
            cropped = cv2.rotate(cropped, cv2.ROTATE_180)
        elif orient == 270:
            cropped = cv2.rotate(cropped, cv2.ROTATE_90_COUNTERCLOCKWISE)
        return cropped

    @staticmethod
    def rotate_rects_180(rects, img_w, img_h):
        """将选框坐标在大图旋转180度后进行几何映射，并将朝向调整180度"""
        transformed = []
        for r in rects:
            nr = dict(r)
            w = int(r.get("w", 0))
            h = int(r.get("h", 0))
            x = int(r.get("x", 0))
            y = int(r.get("y", 0))
            nr["x"] = max(0, img_w - x - w)
            nr["y"] = max(0, img_h - y - h)
            nr["w"] = w
            nr["h"] = h

            if "rotated" in r and r["rotated"]:
                rot = dict(r["rotated"])
                cx = float(rot.get("cx", 0))
                cy = float(rot.get("cy", 0))
                rot["cx"] = float(img_w) - cx
                rot["cy"] = float(img_h) - cy
                if "points" in rot and rot["points"]:
                    rot["points"] = [[float(img_w) - p[0], float(img_h) - p[1]] for p in rot["points"]]
                nr["rotated"] = rot

            old_orient = int(r.get("orient", 0) or 0)
            nr["orient"] = (old_orient + 180) % 360
            if "flip180" in nr:
                nr["flip180"] = not nr["flip180"]
            transformed.append(nr)
        return transformed

    @staticmethod
    def format_crop_name(template, original_name, index, ext="jpg"):
        """
        根据模板生成文件名。
        支持占位符:
          - {original}: 原文件名（不带扩展名）
          - {index}: 索引数字 1, 2, 3...
          - {index:02d}: 2位补零 01, 02...
          - {index:03d}: 3位补零 001, 002...
        """
        if not template or not template.strip():
            template = "{original}_{index:02d}"

        stem, _ = os.path.splitext(original_name)

        name = template.replace("{original}", stem)
        name = name.replace("{index:02d}", f"{index:02d}")
        name = name.replace("{index:03d}", f"{index:03d}")
        name = name.replace("{index}", str(index))

        for invalid_char in r'<>:"/\|?*':
            name = name.replace(invalid_char, "_")

        ext_clean = ext.lower().lstrip(".")
        return f"{name}.{ext_clean}"

    @staticmethod
    def imread(path, flags=cv2.IMREAD_COLOR):
        """读取图片；兼容 Windows 中文与特殊字符路径。"""
        if not path or not os.path.isfile(path):
            return None
        try:
            with open(path, "rb") as f:
                data = f.read()
            if not data:
                return None
            nparr = np.frombuffer(data, np.uint8)
            return cv2.imdecode(nparr, flags)
        except Exception:
            return None

    @staticmethod
    def imwrite(path, img, quality=100):
        """写入图片；兼容 Windows 中文路径，并支持 JPEG 质量参数。"""
        ext = (os.path.splitext(path)[1] or ".jpg").lower()
        params = []
        if ext in [".jpg", ".jpeg"]:
            params = [cv2.IMWRITE_JPEG_QUALITY, quality]
        elif ext == ".png":
            params = [cv2.IMWRITE_PNG_COMPRESSION, 1]

        ok, buffer = cv2.imencode(ext, img, params)
        if not ok:
            return False
        os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
        with open(path, "wb") as f:
            f.write(buffer.tobytes())
        return True

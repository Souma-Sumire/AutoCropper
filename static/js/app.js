// 状态管理
let sessionId = null;
let filesMap = {}; // { fileId: { name, width, height, thumbnail, rects, params, detected, selectedCropIndex, selectedCropIndices, debugImgSrc, _cachedImg, _edgeCanvas, _edgeCtx } }
let currentFileId = null;
let currentDebugMode = 'original'; // 'original' | 'threshold' | 'blurred'
let isImporting = false;
let isConsoleOpen = false;

// DOM 节点 - 左侧面板
const fileInput = document.getElementById('fileInput');
const uploadBtn = document.getElementById('uploadBtn');
const clearAllBtn = document.getElementById('clearAllBtn');
const batchSummaryRow = document.getElementById('batchSummaryRow');
const batchSummary = document.getElementById('batchSummary');
const fileListContainer = document.getElementById('fileListContainer');
const draftIndicator = document.getElementById('draftIndicator');

// 导出与弹窗相关 DOM
const openExportModalBtn = document.getElementById('openExportModalBtn');
const openLastExportDirBtn = document.getElementById('openLastExportDirBtn');
const exportModal = document.getElementById('exportModal');
const closeExportModalBtn = document.getElementById('closeExportModalBtn');
const cancelExportModalBtn = document.getElementById('cancelExportModalBtn');
const modalSummaryHint = document.getElementById('modalSummaryHint');

const customPathRow = document.getElementById('customPathRow');
const customPathInput = document.getElementById('customPathInput');
const browseCustomPathBtn = document.getElementById('browseCustomPathBtn');
const exportPathModeSelect = document.getElementById('exportPathModeSelect');
const exportPathModeGroup = document.getElementById('exportPathModeGroup');
const exportFormatSelect = document.getElementById('exportFormat');
const exportFormatGroup = document.getElementById('exportFormatGroup');
const namingTemplateInput = document.getElementById('namingTemplate');
const flatExportCheck = document.getElementById('flatExport');
const collectObbSampleCheck = document.getElementById('collectObbSample');
const exportBtn = document.getElementById('exportBtn');
const statusToast = document.getElementById('statusToast');

let lastExportDirectory = localStorage.getItem('autocropper_last_export_dir') || '';

// DOM 节点 - 中间单页聚焦工作区与右侧唯一检查器
const workbenchLayout = document.getElementById('workbenchLayout');
const canvasViewport = document.getElementById('canvasViewport');
const workspaceView = document.getElementById('workspaceView');
const workspaceFileName = document.getElementById('workspaceFileName');
const workspaceFileDim = document.getElementById('workspaceFileDim');
const workspaceFilePager = document.getElementById('workspaceFilePager');
const zoomLevelBtn = document.getElementById('zoomLevelBtn');
const resetViewBtn = document.getElementById('resetViewBtn');
const prevFileBtn = document.getElementById('prevFileBtn');
const nextFileBtn = document.getElementById('nextFileBtn');
const workspacePageIndex = document.getElementById('workspacePageIndex');
const mainCropStrip = document.getElementById('mainCropStrip');
const dropZone = document.getElementById('dropZone');
const mainCanvas = document.getElementById('mainCanvas');
const canvasBox = mainCanvas ? mainCanvas.parentElement : null;

let viewX = 0;
let viewY = 0;
let viewScale = 1;
let isSpaceDown = false;
let viewInitializedForFileId = null;
let viewIsAutoFit = true;

const panelRight = document.getElementById('panelRight');
const autoRotateCheck = document.getElementById('autoRotateCheck');
const paddingRange = document.getElementById('paddingRange');
const paddingNum = document.getElementById('paddingNum');
const restoreObbBtn = document.getElementById('restoreObbBtn');
const reDetectBtn = document.getElementById('reDetectBtn');
const syncParamsBtn = document.getElementById('syncParamsBtn');
const resetSelectedCropBtn = document.getElementById('resetSelectedCropBtn');

const consoleToggle = document.getElementById('consoleToggle');
const consoleDrawer = document.getElementById('consoleDrawer');
const consoleLog = document.getElementById('consoleLog');
const dragOverlay = document.getElementById('dragOverlay');
const viewportLoading = document.getElementById('viewportLoading');
const loadingProgressFill = document.getElementById('loadingProgressFill');
const loadingPercentText = document.getElementById('loadingPercentText');
const loadingFilename = document.getElementById('loadingFilename');
const loadingCountText = document.getElementById('loadingCountText');
const loadingDetail = document.getElementById('loadingDetail');

function log(message) {
    const now = new Date();
    const timeStr = now.toTimeString().split(' ')[0];
    const fullMsg = `[${timeStr}] ${message}`;
    if (consoleLog) {
        consoleLog.value += `\n${fullMsg}`;
        consoleLog.scrollTop = consoleLog.scrollHeight;
    }
}

function setSegmentedValue(groupEl, hiddenInput, val) {
    if (hiddenInput) hiddenInput.value = val;
    if (!groupEl) return;
    groupEl.querySelectorAll('.seg-btn').forEach(btn => {
        btn.classList.toggle('active', btn.dataset.value === val);
    });
}

function setSegmentedDisabled(groupEl, disabled) {
    if (!groupEl) return;
    groupEl.querySelectorAll('.seg-btn').forEach(btn => {
        btn.disabled = disabled;
    });
}

function setExportBusy(busy, label) {
    const isLocked = busy || isImporting;
    if (exportBtn) {
        exportBtn.disabled = isLocked || Object.keys(filesMap).length === 0;
        if (busy) exportBtn.textContent = label || '正在导出…';
    }
    if (openExportModalBtn) {
        openExportModalBtn.disabled = isLocked || Object.keys(filesMap).length === 0;
        if (busy) openExportModalBtn.textContent = label || '正在导出…';
    }
    if (!busy) {
        updateBatchSummary();
    }
    if (openLastExportDirBtn) openLastExportDirBtn.disabled = isLocked;
    if (exportPathModeSelect) exportPathModeSelect.disabled = isLocked;
    setSegmentedDisabled(exportPathModeGroup, isLocked);
    if (customPathInput) customPathInput.disabled = isLocked;
    if (browseCustomPathBtn) browseCustomPathBtn.disabled = isLocked;
    if (exportFormatSelect) exportFormatSelect.disabled = isLocked;
    setSegmentedDisabled(exportFormatGroup, isLocked);
    if (namingTemplateInput) namingTemplateInput.disabled = isLocked;
    if (flatExportCheck) flatExportCheck.disabled = isLocked;
}

let toastTimer = null;
function showToast(message, duration = 2000, actionText = '', actionCallback = null) {
    if (!statusToast) return;
    statusToast.innerHTML = '';
    const textSpan = document.createElement('span');
    textSpan.innerText = message;
    statusToast.appendChild(textSpan);

    if (actionText && typeof actionCallback === 'function') {
        const actionBtn = document.createElement('button');
        actionBtn.innerText = actionText;
        actionBtn.style.marginLeft = '10px';
        actionBtn.style.padding = '2px 8px';
        actionBtn.style.background = 'rgba(255, 255, 255, 0.2)';
        actionBtn.style.border = '1px solid rgba(255, 255, 255, 0.4)';
        actionBtn.style.color = '#fff';
        actionBtn.style.borderRadius = '4px';
        actionBtn.style.cursor = 'pointer';
        actionBtn.style.fontSize = '12px';
        actionBtn.addEventListener('click', (e) => {
            e.stopPropagation();
            actionCallback();
        });
        statusToast.appendChild(actionBtn);
    }

    statusToast.style.display = 'inline-flex';
    statusToast.style.alignItems = 'center';
    statusToast.style.opacity = '1';
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
        statusToast.style.opacity = '0';
        setTimeout(() => {
            statusToast.style.display = 'none';
        }, 200);
    }, duration);
}

async function openExportFolder(folderPath) {
    const target = (folderPath || lastExportDirectory || '').trim();
    if (!target) {
        showToast('暂无已导出的本地文件夹记录');
        return;
    }
    try {
        const res = await fetch('/api/open_folder', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ path: target })
        });
        const data = await res.json();
        if (!res.ok || !data.success) {
            showToast(`无法打开文件夹: ${data.error || '路径可能不存在'}`);
        } else {
            showToast(`已在系统资源管理器中打开: ${data.path}`);
        }
    } catch (err) {
        showToast(`打开文件夹失败: ${err.message || err}`);
    }
}

function updateOpenExportDirBtn() {
    if (!openLastExportDirBtn) return;
    if (lastExportDirectory && typeof lastExportDirectory === 'string' && lastExportDirectory.trim().length > 0) {
        openLastExportDirBtn.style.display = 'block';
    } else {
        openLastExportDirBtn.style.display = 'none';
    }
}

if (openLastExportDirBtn) {
    openLastExportDirBtn.addEventListener('click', () => {
        openExportFolder(lastExportDirectory);
    });
}

// 工作区状态持久化与路径偏好记忆
const WORKSPACE_STORAGE_KEY = 'autocropper_saved_state_v2';
const PATH_PREF_KEY = 'autocropper_path_pref_v1';

function updateExportPathUi() {
    const mode = exportPathModeSelect ? exportPathModeSelect.value : 'custom';
    if (mode === 'zip') {
        if (customPathRow) customPathRow.style.display = 'none';
        if (exportDestHint) {
            exportDestHint.innerText = '保存位置: 浏览器默认下载目录 (ZIP 压缩包)';
            exportDestHint.style.color = 'var(--text-secondary)';
        }
    } else {
        if (customPathRow) customPathRow.style.display = 'flex';
        const cPath = (customPathInput && customPathInput.value.trim()) ? customPathInput.value.trim() : '';
        if (exportDestHint) {
            if (cPath) {
                exportDestHint.innerText = `保存位置: ${cPath}`;
                exportDestHint.style.color = 'var(--text-secondary)';
            } else {
                exportDestHint.innerText = '保存位置: 请点击“浏览...”选择保存文件夹，或直接输入路径';
                exportDestHint.style.color = '#dc2626';
            }
        }
    }
    savePathPreferences();
}

function savePathPreferences() {
    try {
        const mode = exportPathModeSelect ? exportPathModeSelect.value : 'custom';
        const pref = {
            mode,
            customPath: customPathInput ? customPathInput.value.trim() : '',
            format: exportFormatSelect ? exportFormatSelect.value : 'jpg',
            naming: namingTemplateInput ? namingTemplateInput.value : '{original}_{index:02d}',
            flat: !!(flatExportCheck && flatExportCheck.checked),
            collectSample: collectObbSampleCheck ? !!collectObbSampleCheck.checked : true,
            lastExportDirectory: lastExportDirectory || ''
        };
        localStorage.setItem(PATH_PREF_KEY, JSON.stringify(pref));
        if (lastExportDirectory) {
            localStorage.setItem('autocropper_last_export_dir', lastExportDirectory);
        }
    } catch (_) {}
}

function loadPathPreferences() {
    try {
        const raw = localStorage.getItem(PATH_PREF_KEY);
        const storedLastDir = localStorage.getItem('autocropper_last_export_dir') || '';
        if (storedLastDir) {
            lastExportDirectory = storedLastDir;
            updateOpenExportDirBtn();
        }

        if (!raw) {
            if (lastExportDirectory && customPathInput && !customPathInput.value) {
                customPathInput.value = lastExportDirectory;
            }
            updateExportPathUi();
            return;
        }

        const pref = JSON.parse(raw);
        if (pref.customPath && customPathInput) {
            customPathInput.value = pref.customPath;
        } else if (lastExportDirectory && customPathInput && !customPathInput.value) {
            customPathInput.value = lastExportDirectory;
        }

        if (pref.lastExportDirectory && !lastExportDirectory) {
            lastExportDirectory = pref.lastExportDirectory;
            updateOpenExportDirBtn();
        }

        if (pref.format && exportFormatSelect) {
            setSegmentedValue(exportFormatGroup, exportFormatSelect, pref.format);
        }
        if (pref.naming && namingTemplateInput) namingTemplateInput.value = pref.naming;
        if (typeof pref.flat === 'boolean' && flatExportCheck) flatExportCheck.checked = pref.flat;
        if (typeof pref.collectSample === 'boolean' && collectObbSampleCheck) collectObbSampleCheck.checked = pref.collectSample;

        if (pref.mode && exportPathModeSelect) {
            const modeVal = (pref.mode === 'zip') ? 'zip' : 'custom';
            setSegmentedValue(exportPathModeGroup, exportPathModeSelect, modeVal);
        }
        updateExportPathUi();
    } catch (_) {}
}


function saveWorkspaceState(isManual = false) {
    if (isImporting) return;
    savePathPreferences();

    const fileIds = Object.keys(filesMap);
    if (fileIds.length === 0 || !sessionId) {
        if (isManual) showToast('当前暂无可保存的工作区数据');
        return;
    }

    try {
        const filesData = fileIds.map(fid => {
            const f = filesMap[fid];
            return {
                fileId: fid,
                name: f.name,
                source_path: f.source_path || '',
                source_dir: f.source_dir || '',
                width: f.width,
                height: f.height,
                params: f.params,
                rects: f.rects || [],
                initialRects: Array.isArray(f.initialRects) ? f.initialRects : null,
                initialPadding: (typeof f.initialPadding === 'number') ? f.initialPadding : null,
                debugMode: f.debugMode || 'original',
                selectedCropIndex: f.selectedCropIndex,
                selectedCropIndices: Array.from(f.selectedCropIndices || [])
            };
        });

        const stateObj = {
            version: 2,
            timestamp: Date.now(),
            sessionId: sessionId,
            currentFileId: currentFileId,
            files: filesData
        };

        localStorage.setItem(WORKSPACE_STORAGE_KEY, JSON.stringify(stateObj));

        if (draftIndicator) {
            draftIndicator.innerText = '已自动保存';
            draftIndicator.style.display = 'inline';
            draftIndicator.classList.add('saved');
        }

        if (isManual) {
            let totalRects = 0;
            fileIds.forEach(id => {
                totalRects += (filesMap[id].rects || []).filter(r => !r.excluded).length;
            });
            showToast(`编辑进度已保存 (共 ${fileIds.length} 张原图 · ${totalRects} 个切片，关闭页面不丢失)`);
            log(`编辑进度已保存到本地缓存 (Ctrl+S)`);
        }
    } catch (e) {
        log(`保存状态异常: ${e}`);
        if (isManual) showToast('保存状态异常，请查看控制台');
    }
}

let autoSaveTimer = null;
function scheduleAutoSaveState() {
    clearTimeout(autoSaveTimer);
    autoSaveTimer = setTimeout(() => {
        saveWorkspaceState(false);
    }, 500);
}

async function restoreWorkspaceState() {
    loadPathPreferences();

    try {
        const raw = localStorage.getItem(WORKSPACE_STORAGE_KEY);
        if (!raw) return;
        const stateObj = JSON.parse(raw);
        if (!stateObj || !stateObj.sessionId || !Array.isArray(stateObj.files) || stateObj.files.length === 0) {
            return;
        }

        const checkRes = await fetch('/api/check_session', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ session_id: stateObj.sessionId })
        });
        const checkData = await checkRes.json();
        if (!checkData.valid) {
            log('检测到历史工作区记录，但服务端缓存已过期，请重新添加图片。');
            return;
        }

        sessionId = stateObj.sessionId;
        filesMap = {};

        stateObj.files.forEach(f => {
            const fid = f.fileId;
            filesMap[fid] = {
                name: f.name,
                source_path: f.source_path || '',
                source_dir: f.source_dir || '',
                width: f.width,
                height: f.height,
                thumbnail: `/api/get_file_preview?session_id=${sessionId}&file_id=${fid}`,
                rects: f.rects || [],
                initialRects: Array.isArray(f.initialRects) ? f.initialRects : null,
                initialPadding: (typeof f.initialPadding === 'number')
                    ? f.initialPadding
                    : ((f.params && typeof f.params.padding === 'number') ? f.params.padding : 5),
                undoStack: [],
                redoStack: [],
                detected: true,
                selectedCropIndex: (f.selectedCropIndex !== undefined) ? f.selectedCropIndex : 0,
                selectedCropIndices: new Set(f.selectedCropIndices || [0]),
                params: {
                    padding: (f.params && typeof f.params.padding === 'number') ? f.params.padding : 5,
                    auto_rotate: (f.params && f.params.auto_rotate !== undefined) ? !!f.params.auto_rotate : true
                },
                debugMode: 'original',
                _cachedImg: null,
                _edgeCanvas: null,
                _edgeCtx: null
            };
        });

        currentFileId = stateObj.currentFileId && filesMap[stateObj.currentFileId]
            ? stateObj.currentFileId
            : Object.keys(filesMap)[0];

        renderFileList();
        updateBatchSummary();
        updateExportPathUi();

        if (currentFileId) {
            selectFile(currentFileId, true);
        }

        showToast(`已恢复上次工作状态 (${stateObj.files.length} 个文件)`);
        log(`已自动恢复上次工作状态 (会话: ${sessionId.slice(0, 8)}..., 文件: ${stateObj.files.length} 个)`);
    } catch (err) {
        log(`恢复工作状态异常: ${err}`);
    }
}

async function readApiError(res, fallback) {
    try {
        const data = await res.json();
        return data.error || fallback;
    } catch (_) {
        return `${fallback} (HTTP ${res.status})`;
    }
}

function base64ToUint8Array(b64) {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
}

const CRC32_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let i = 0; i < 256; i++) {
        let c = i;
        for (let k = 0; k < 8; k++) c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1);
        table[i] = c >>> 0;
    }
    return table;
})();

function crc32(bytes) {
    let c = 0xFFFFFFFF;
    for (let i = 0; i < bytes.length; i++) {
        c = CRC32_TABLE[(c ^ bytes[i]) & 0xFF] ^ (c >>> 8);
    }
    return (c ^ 0xFFFFFFFF) >>> 0;
}

function encodeUtf8(str) {
    return new TextEncoder().encode(str);
}

function buildStoreZip(entries) {
    const localParts = [];
    const centralParts = [];
    let offset = 0;
    const GP_UTF8 = 0x0800;

    for (const entry of entries) {
        const nameBytes = encodeUtf8(entry.name);
        const data = entry.data;
        const crc = crc32(data);
        const size = data.length;

        const local = new Uint8Array(30 + nameBytes.length);
        const lv = new DataView(local.buffer);
        lv.setUint32(0, 0x04034b50, true);
        lv.setUint16(4, 20, true);
        lv.setUint16(6, GP_UTF8, true);
        lv.setUint16(8, 0, true);
        lv.setUint32(14, crc, true);
        lv.setUint32(18, size, true);
        lv.setUint32(22, size, true);
        lv.setUint16(26, nameBytes.length, true);
        local.set(nameBytes, 30);

        const central = new Uint8Array(46 + nameBytes.length);
        const cv = new DataView(central.buffer);
        cv.setUint32(0, 0x02014b50, true);
        cv.setUint16(4, 20, true);
        cv.setUint16(6, 20, true);
        cv.setUint16(8, GP_UTF8, true);
        cv.setUint16(10, 0, true);
        cv.setUint32(16, crc, true);
        cv.setUint32(20, size, true);
        cv.setUint32(24, size, true);
        cv.setUint16(28, nameBytes.length, true);
        cv.setUint32(42, offset, true);
        central.set(nameBytes, 46);

        localParts.push(local, data);
        centralParts.push(central);
        offset += local.length + data.length;
    }

    const centralSize = centralParts.reduce((n, p) => n + p.length, 0);
    const end = new Uint8Array(22);
    const ev = new DataView(end.buffer);
    ev.setUint32(0, 0x06054b50, true);
    ev.setUint16(8, entries.length, true);
    ev.setUint16(10, entries.length, true);
    ev.setUint32(12, centralSize, true);
    ev.setUint32(16, offset, true);

    return new Blob([...localParts, ...centralParts, end], { type: 'application/zip' });
}

function downloadBlobNative(blob, filename) {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    a.rel = 'noopener';
    a.style.display = 'none';
    document.body.appendChild(a);
    a.click();
    setTimeout(() => {
        URL.revokeObjectURL(url);
        a.remove();
    }, 1500);
}

function naturalCompare(a, b) {
    const ax = [], bx = [];
    a.replace(/(\d+)|(\D+)/g, (_, $1, $2) => {
        ax.push($1 ? parseInt($1, 10) : $2);
    });
    b.replace(/(\d+)|(\D+)/g, (_, $1, $2) => {
        bx.push($1 ? parseInt($1, 10) : $2);
    });
    while (ax.length && bx.length) {
        const an = ax.shift();
        const bn = bx.shift();
        if (an !== bn) {
            const typeA = typeof an;
            const typeB = typeof bn;
            if (typeA === 'number' && typeB === 'number') {
                return an - bn;
            }
            return an.toString().localeCompare(bn.toString(), 'zh-CN');
        }
    }
    return ax.length - bx.length;
}

function getSortedFileIds() {
    return Object.keys(filesMap).sort((a, b) => naturalCompare(filesMap[a].name, filesMap[b].name));
}

function setImportUi(active, current = 0, total = 0, name = '', detail = '') {
    isImporting = active;
    if (active) {
        if (viewportLoading) viewportLoading.style.display = 'flex';
        const pct = total > 0 ? Math.min(100, Math.round((current / total) * 100)) : 0;

        if (loadingProgressFill) loadingProgressFill.style.width = `${pct}%`;
        if (loadingPercentText) loadingPercentText.innerText = `${pct}%`;
        if (loadingFilename) loadingFilename.innerText = name || '准备导入...';
        if (loadingCountText) loadingCountText.innerText = `[${Math.min(total, Math.ceil(current))} / ${total}]`;
        if (loadingDetail) loadingDetail.innerText = detail || '正在运行 OBB 旋转框检测与朝向识别...';

        uploadBtn.disabled = true;
        uploadBtn.textContent = total ? `导入中 ${Math.min(total, Math.ceil(current))}/${total}` : '导入中…';
        setExportBusy(true, '导入中…');
    } else {
        if (viewportLoading) viewportLoading.style.display = 'none';
        if (loadingProgressFill) loadingProgressFill.style.width = '0%';
        uploadBtn.disabled = false;
        uploadBtn.textContent = '添加本地图片';
        setExportBusy(false);
    }
}

function updateBatchSummary() {
    const fileIds = Object.keys(filesMap);
    const totalFiles = fileIds.length;
    let totalCrops = 0;
    fileIds.forEach(id => {
        const validRects = (filesMap[id].rects || []).filter(r => !r.excluded);
        totalCrops += validRects.length;
    });
    const summaryText = `共 ${totalFiles} 个文件 · ${totalCrops} 张切片`;
    if (batchSummaryRow) {
        batchSummaryRow.style.display = totalFiles > 0 ? 'flex' : 'none';
    }
    if (batchSummary) {
        batchSummary.innerText = summaryText;
    }
    if (modalSummaryHint) {
        modalSummaryHint.innerText = summaryText;
    }

    const hasCrops = totalCrops > 0;
    const openBtnText = hasCrops ? `导出切片 (${totalCrops})` : (totalFiles > 0 ? '正在识别图片...' : '导出切片');

    if (openExportModalBtn) {
        openExportModalBtn.disabled = !hasCrops || isImporting;
        openExportModalBtn.innerText = openBtnText;
    }
    if (exportBtn) {
        exportBtn.disabled = !hasCrops || isImporting;
        exportBtn.innerText = hasCrops ? `确认导出 (${totalCrops})` : '确认导出';
    }
}

function setFileDebugMode(fileId, mode) {
    const fid = fileId || currentFileId;
    if (!fid || !filesMap[fid]) return;
    const fileData = filesMap[fid];
    fileData.debugMode = mode;

    const cardTabs = document.querySelectorAll(`.card-tab-btn[data-file-id="${fid}"]`);
    cardTabs.forEach(btn => {
        if (btn.getAttribute('data-mode') === mode) btn.classList.add('active');
        else btn.classList.remove('active');
    });

    if (fid === currentFileId) {
        currentDebugMode = mode;
    }

    const modeName = mode === 'original' ? '原图与选框' : mode === 'threshold' ? '二值化调试' : '灰度模糊';
    log(`[${fileData.name}] 切换视图到: ${modeName}`);

    if (mode === 'original' && fileData.detected) {
        drawCanvas(fid);
        renderCropPreviews(fid);
    } else {
        requestPreview(fid);
    }
}

// 犄角旮旯：右下角控制台弹层控制
const closeLogBtn = document.getElementById('closeLogBtn');
const clearLogBtn = document.getElementById('clearLogBtn');

if (consoleToggle) {
    consoleToggle.addEventListener('click', () => {
        isConsoleOpen = !isConsoleOpen;
        if (consoleDrawer) consoleDrawer.style.display = isConsoleOpen ? 'flex' : 'none';
    });
}
if (closeLogBtn) {
    closeLogBtn.addEventListener('click', () => {
        isConsoleOpen = false;
        if (consoleDrawer) consoleDrawer.style.display = 'none';
    });
}
if (clearLogBtn) {
    clearLogBtn.addEventListener('click', () => {
        if (consoleLog) consoleLog.value = '';
    });
}

uploadBtn.addEventListener('click', async () => {
    if (isImporting) return;
    try {
        const res = await fetch('/api/pick_images', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ session_id: sessionId || '' })
        });
        if (res.ok) {
            const data = await res.json();
            if (data.cancelled) return;
            if (data.files && data.files.length > 0) {
                if (!sessionId && data.session_id) sessionId = data.session_id;
                const sortedFiles = [...data.files].sort((a, b) => naturalCompare(a.filename || '', b.filename || ''));
                const firstId = sortedFiles[0].file_id;
                for (const item of sortedFiles) {
                    filesMap[item.file_id] = {
                        name: item.filename,
                        source_path: item.source_path || '',
                        source_dir: item.source_dir || '',
                        width: item.width,
                        height: item.height,
                        thumbnail: item.thumbnail,
                        rects: [],
                        undoStack: [],
                        redoStack: [],
                        detected: false,
                        selectedCropIndex: 0,
                        selectedCropIndices: new Set([0]),
                        params: {
                            padding: 5,
                            auto_rotate: true
                        },
                        debugImgSrc: null,
                        _cachedImg: null,
                        _edgeCanvas: null,
                        _edgeCtx: null
                    };
                }
                renderFileList();
                updateBatchSummary();
                updateExportPathUi();
                showToast(`已成功添加 ${sortedFiles.length} 张本地图片`);
                log(`已成功添加 ${sortedFiles.length} 张图片，原图目录: ${sortedFiles[0].source_dir || '本地'}`);
                (async () => {
                    for (let i = 0; i < sortedFiles.length; i++) {
                        const fid = sortedFiles[i].file_id;
                        await silentRequestPreview(fid);
                        if (!currentFileId && i === 0) {
                            selectFile(fid);
                        }
                    }
                    if (!currentFileId && firstId && filesMap[firstId]) {
                        selectFile(firstId);
                    }
                    renderFileList();
                    updateBatchSummary();
                })();
                return;
            }
        }
    } catch (_) {}
    fileInput.click();
});
fileInput.addEventListener('change', (e) => handleFiles(e.target.files));

if (clearAllBtn) {
    clearAllBtn.addEventListener('click', () => {
        if (Object.keys(filesMap).length === 0) return;
        if (!confirm('确认清空所有已载入的图片吗？')) return;
        if (sessionId) {
            fetch('/api/clear_session', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ session_id: sessionId })
            }).catch(() => {});
            sessionId = null;
        }
        filesMap = {};
        currentFileId = null;
        renderFileList();
        updateBatchSummary();
        if (workbenchLayout) workbenchLayout.classList.add('is-empty');
        if (workspaceView) workspaceView.style.display = 'none';
        if (panelRight) panelRight.style.display = 'none';
        if (draftIndicator) draftIndicator.style.display = 'none';
        if (consoleDrawer) {
            isConsoleOpen = false;
            consoleDrawer.style.display = 'none';
        }
        if (dropZone) dropZone.style.display = 'block';
        setExportBusy(false);
        log('已清空所有图片数据并释放本地临时缓存。');
    });
}

// 全局彻底拦截浏览器默认拖放行为，防止在标签页中直接打开图片
let dragCounter = 0;
let isInternalDragging = false;

// 彻底禁止页面内图片等元素的内部拖拽，避免误触发操作系统外部文件导入流程
window.addEventListener('dragstart', (e) => {
    isInternalDragging = true;
    if (e.target && (e.target.tagName === 'IMG' || e.target.closest('.crop-preview-item, .stream-container, .workbench-layout'))) {
        e.preventDefault();
        return false;
    }
}, true);

window.addEventListener('dragend', () => {
    isInternalDragging = false;
    dragCounter = 0;
    if (dragOverlay) dragOverlay.style.display = 'none';
}, true);

['dragenter', 'dragover', 'dragleave', 'drop'].forEach(evtName => {
    window.addEventListener(evtName, (e) => {
        e.preventDefault();
    }, false);
    document.addEventListener(evtName, (e) => {
        e.preventDefault();
    }, false);
});

window.addEventListener('dragenter', (e) => {
    e.preventDefault();
    if (isInternalDragging) return;
    const types = e.dataTransfer ? Array.from(e.dataTransfer.types || []) : [];
    if (types.includes('Files')) {
        dragCounter++;
        if (dragOverlay) dragOverlay.style.display = 'flex';
    }
}, false);

window.addEventListener('dragover', (e) => {
    e.preventDefault();
    if (isInternalDragging) {
        if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
        return;
    }
    if (e.dataTransfer) {
        e.dataTransfer.dropEffect = 'copy';
    }
}, false);

window.addEventListener('dragleave', (e) => {
    e.preventDefault();
    if (isInternalDragging) return;
    dragCounter--;
    if (dragCounter <= 0) {
        dragCounter = 0;
        if (dragOverlay) dragOverlay.style.display = 'none';
    }
}, false);

window.addEventListener('drop', (e) => {
    e.preventDefault();
    dragCounter = 0;
    if (dragOverlay) dragOverlay.style.display = 'none';
    if (isInternalDragging) {
        isInternalDragging = false;
        return;
    }
    const dt = e.dataTransfer;
    if (dt && dt.files && dt.files.length > 0) {
        handleFiles(dt.files);
    }
}, false);

if (dropZone) {
    dropZone.addEventListener('click', () => uploadBtn.click());
    dropZone.addEventListener('dragover', (e) => {
        e.preventDefault();
        if (isInternalDragging) {
            if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
            return;
        }
        if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    }, false);
    dropZone.addEventListener('drop', (e) => {
        e.preventDefault();
        dragCounter = 0;
        if (dragOverlay) dragOverlay.style.display = 'none';
        if (isInternalDragging) {
            isInternalDragging = false;
            return;
        }
        const dt = e.dataTransfer;
        if (dt && dt.files && dt.files.length > 0) {
            handleFiles(dt.files);
        }
    }, false);
}

async function handleFiles(files) {
    if (files.length === 0 || isImporting) return;

    const fileList = Array.from(files).sort((a, b) => naturalCompare(a.name, b.name));
    log(`准备上传并预处理 ${fileList.length} 个文件...`);
    setImportUi(true, 0, fileList.length, fileList[0]?.name || '', '准备批量导入与预处理...');

    try {
        for (let i = 0; i < fileList.length; i++) {
            const file = fileList[i];
            setImportUi(true, i + 0.1, fileList.length, file.name, '正在上传原始图像并生成预览...');
            log(`正在上传 [${i + 1}/${fileList.length}]: ${file.name}`);

            const formData = new FormData();
            formData.append('file', file);
            if (sessionId) {
                formData.append('session_id', sessionId);
            }

            try {
                const res = await fetch('/api/upload', { method: 'POST', body: formData });
                const data = await res.json();
                if (data.error) {
                    log(`上传失败: ${file.name} - ${data.error}`);
                    continue;
                }

                if (!sessionId) {
                    sessionId = data.session_id;
                }

                const fileId = data.file_id;

                filesMap[fileId] = {
                    name: data.filename,
                    source_path: data.source_path || '',
                    source_dir: data.source_dir || '',
                    width: data.width,
                    height: data.height,
                    thumbnail: data.thumbnail,
                    rects: [],
                    initialRects: null,
                    initialPadding: 5,
                    undoStack: [],
                    redoStack: [],
                    detected: false,
                    selectedCropIndex: 0,
                    selectedCropIndices: new Set([0]),
                    params: {
                        padding: 5,
                        auto_rotate: true
                    },
                    debugImgSrc: null,
                    _cachedImg: null,
                    _edgeCanvas: null,
                    _edgeCtx: null
                };

                setImportUi(true, i + 0.6, fileList.length, file.name, `正在运行 OBB 模型检测旋转框...`);
                renderFileList();
                updateBatchSummary();
                await silentRequestPreview(fileId);

                const validCrops = (filesMap[fileId].rects || []).filter(r => !r.excluded).length;
                setImportUi(true, i + 1, fileList.length, file.name, `已检出 ${validCrops} 张照片 [${i + 1}/${fileList.length}]`);
                log(`[${file.name}] OBB 检出照片: ${validCrops} 张`);

                // 首张图片就绪后直接在底层激活显示
                if (!currentFileId && i === 0) {
                    selectFile(fileId);
                }
            } catch (err) {
                log(`上传通信异常: ${err}`);
            }
        }

        log(`批量文件上传处理完成。`);
        renderFileList();
        updateExportPathUi();
        const sortedIds = getSortedFileIds();
        if (sortedIds.length > 0 && (!currentFileId || !filesMap[currentFileId])) {
            selectFile(sortedIds[0]);
        }
    } finally {
        setImportUi(false);
    }
}

function renderFileList() {
    fileListContainer.innerHTML = '';
    const sortedIds = getSortedFileIds();

    sortedIds.forEach(id => {
        const item = filesMap[id];
        const validRectsCount = (item.rects || []).filter(r => !r.excluded).length;

        const el = document.createElement('div');
        el.className = 'file-item' + (id === currentFileId ? ' active' : '');
        el.id = `file-${id}`;
        el.innerHTML = `
            <span class="file-name">${item.name}</span>
            <span class="badge" id="badge-${id}">${validRectsCount}</span>
        `;
        el.addEventListener('click', () => selectFile(id, true));
        fileListContainer.appendChild(el);
    });

    renderWorkspaceHeader();
}

function renderWorkspaceHeader() {
    const sortedIds = getSortedFileIds();
    if (sortedIds.length === 0 || !currentFileId || !filesMap[currentFileId]) {
        if (workbenchLayout) workbenchLayout.classList.add('is-empty');
        if (workspaceView) workspaceView.style.display = 'none';
        if (panelRight) panelRight.style.display = 'none';
        if (dropZone) dropZone.style.display = 'block';
        return;
    }

    if (workbenchLayout) workbenchLayout.classList.remove('is-empty');
    if (dropZone) dropZone.style.display = 'none';
    if (workspaceView) workspaceView.style.display = 'flex';
    if (panelRight) panelRight.style.display = 'flex';

    const fileData = filesMap[currentFileId];
    if (workspaceFileName) workspaceFileName.innerText = fileData.name;
    if (workspaceFileDim) workspaceFileDim.innerText = `${fileData.width}×${fileData.height}`;

    const idx = sortedIds.indexOf(currentFileId);
    if (workspaceFilePager) {
        workspaceFilePager.style.display = sortedIds.length > 1 ? 'flex' : 'none';
    }
    if (workspacePageIndex) {
        workspacePageIndex.innerText = `${idx + 1} / ${sortedIds.length}`;
    }
    if (prevFileBtn) prevFileBtn.disabled = idx <= 0;
    if (nextFileBtn) nextFileBtn.disabled = idx >= sortedIds.length - 1;
    updateInspectorActionStates();
}

function bindInspectorEvents() {
    if (autoRotateCheck) {
        autoRotateCheck.addEventListener('change', (e) => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            filesMap[currentFileId].params.auto_rotate = e.target.checked;
            drawCanvas(currentFileId);
            renderCropPreviews(currentFileId);
            scheduleAutoSaveState();
        });
    }

    let paddingDragging = false;
    let pendingPaddingSnapshot = null;

    if (paddingRange && paddingNum) {
        const startPadDrag = () => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            paddingDragging = true;
            pendingPaddingSnapshot = createSnapshot(currentFileId);
        };
        paddingRange.addEventListener('mousedown', startPadDrag);
        paddingRange.addEventListener('touchstart', startPadDrag, { passive: true });

        paddingRange.addEventListener('input', (e) => {
            const fid = currentFileId;
            if (!fid || !filesMap[fid]) return;
            const newPadding = parseInt(e.target.value, 10) || 0;
            paddingNum.value = newPadding;

            const oldPadding = filesMap[fid].params.padding !== undefined ? filesMap[fid].params.padding : 5;
            const delta = newPadding - oldPadding;
            filesMap[fid].params.padding = newPadding;

            if (delta !== 0) {
                applyPaddingDelta(fid, delta);
                updateInspectorActionStates();
            }
        });

        const finishPaddingDrag = () => {
            if (paddingDragging && currentFileId && filesMap[currentFileId]) {
                paddingDragging = false;
                if (pendingPaddingSnapshot && pendingPaddingSnapshot.padding !== filesMap[currentFileId].params.padding) {
                    pushUndoState(currentFileId, pendingPaddingSnapshot);
                    scheduleAutoSaveState();
                }
                pendingPaddingSnapshot = null;
                updateInspectorActionStates();
            }
        };
        paddingRange.addEventListener('change', finishPaddingDrag);
        paddingRange.addEventListener('mouseup', finishPaddingDrag);
        paddingRange.addEventListener('touchend', finishPaddingDrag);

        paddingNum.addEventListener('change', (e) => {
            const fid = currentFileId;
            if (!fid || !filesMap[fid]) return;
            const newPadding = Math.max(-20, Math.min(20, parseInt(e.target.value, 10) || 0));
            paddingRange.value = newPadding;
            paddingNum.value = newPadding;

            const oldPadding = filesMap[fid].params.padding !== undefined ? filesMap[fid].params.padding : 5;
            const delta = newPadding - oldPadding;

            if (delta !== 0) {
                pushUndoState(fid);
                filesMap[fid].params.padding = newPadding;
                applyPaddingDelta(fid, delta);
                scheduleAutoSaveState();
                updateInspectorActionStates();
            }
        });
    }

    if (restoreObbBtn) {
        restoreObbBtn.addEventListener('click', () => restoreInitialObbRects());
    }

    if (reDetectBtn) {
        reDetectBtn.addEventListener('click', () => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            const fileData = filesMap[currentFileId];
            log(`[${fileData.name}] 重新执行自动检测...`);
            requestPreview(currentFileId, false, { recordUndo: true, replaceClean: true, notify: true });
        });
    }

    if (syncParamsBtn) {
        syncParamsBtn.addEventListener('click', () => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            const fileData = filesMap[currentFileId];
            const srcParams = { ...fileData.params };
            Object.keys(filesMap).forEach(fid => {
                if (fid !== currentFileId) {
                    filesMap[fid].params = { ...srcParams };
                    requestPreview(fid, false, { recordUndo: true, replaceClean: true });
                }
            });
            showToast('已将当前参数同步至全部图片');
            log(`已将 [${fileData.name}] 的参数同步到其他所有图片。`);
        });
    }

    if (resetSelectedCropBtn) {
        resetSelectedCropBtn.addEventListener('click', () => resetSelectedCropsToObb());
    }

    if (zoomLevelBtn) {
        zoomLevelBtn.addEventListener('click', () => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            const img = filesMap[currentFileId]._cachedImg;
            if (!img) return;
            if (Math.abs(viewScale - 1) < 0.02) {
                resetCanvasView(img);
                drawCanvas(currentFileId);
            } else {
                setCanvasZoomCentered(1);
            }
        });
    }
    if (resetViewBtn) {
        resetViewBtn.addEventListener('click', () => {
            if (!currentFileId || !filesMap[currentFileId]) return;
            const img = filesMap[currentFileId]._cachedImg;
            if (img) {
                resetCanvasView(img);
                drawCanvas(currentFileId);
            }
        });
    }
    if (prevFileBtn) {
        prevFileBtn.addEventListener('click', () => navigateToSiblingFile(-1));
    }
    if (nextFileBtn) {
        nextFileBtn.addEventListener('click', () => navigateToSiblingFile(1));
    }
}

bindInspectorEvents();

function syncInspectorControls(params) {
    if (!params) return;
    if (autoRotateCheck) autoRotateCheck.checked = !!params.auto_rotate;
    if (paddingRange) paddingRange.value = params.padding;
    if (paddingNum) paddingNum.value = params.padding;
}

function selectFile(fileId, shouldScroll = false) {
    if (!filesMap[fileId]) return;
    flushPendingNudge();
    currentFileId = fileId;
    const fileData = filesMap[fileId];

    document.querySelectorAll('.file-item').forEach(el => el.classList.remove('active'));
    const activeEl = document.getElementById(`file-${fileId}`);
    if (activeEl) {
        activeEl.classList.add('active');
        if (shouldScroll) {
            activeEl.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
        }
    }

    renderWorkspaceHeader();
    syncInspectorControls(fileData.params);

    const mode = fileData.debugMode || 'original';
    currentDebugMode = mode;

    if (!fileData.detected) {
        requestPreview(fileId);
    } else if (mode !== 'original' && !fileData.debugImgSrc) {
        requestPreview(fileId);
    } else {
        drawCanvas(fileId);
        renderCropPreviews(fileId);
    }
}

function mergeRectsPreserveFlip(oldRects, newRects) {
    return (newRects || []).map((rect, idx) => {
        const prev = oldRects && oldRects[idx];
        let orient = (typeof rect.orient === 'number') ? rect.orient : 0;
        let excluded = false;
        let userModified = false;
        if (prev) {
            if (prev._userOrientModified && typeof prev.orient === 'number') {
                orient = ((prev.orient % 360) + 360) % 360;
                userModified = true;
            } else if (typeof rect.orient === 'number') {
                orient = ((rect.orient % 360) + 360) % 360;
            } else if (typeof prev.orient === 'number') {
                orient = ((prev.orient % 360) + 360) % 360;
            }
            if (prev.excluded !== undefined) excluded = !!prev.excluded;
        }
        return { ...rect, orient, excluded, _userOrientModified: userModified };
    });
}

function cloneRects(rects) {
    return JSON.parse(JSON.stringify(rects || []));
}

function tagObbRects(rects) {
    return (rects || []).map((rect, idx) => ({
        ...rect,
        orient: (typeof rect.orient === 'number') ? ((rect.orient % 360) + 360) % 360 : 0,
        excluded: !!rect.excluded,
        _userOrientModified: false,
        _obbId: `obb_${idx}`
    }));
}

function storeInitialObbBaseline(fileData, taggedRects) {
    fileData.initialRects = cloneRects(taggedRects);
    fileData.initialPadding = (fileData.params && typeof fileData.params.padding === 'number')
        ? fileData.params.padding
        : 5;
}

function isRectSameAsInitial(rect, initRect) {
    if (!rect || !initRect) return false;
    if (getRectOrient(rect) !== getRectOrient(initRect)) return false;
    if (!!rect.excluded !== !!initRect.excluded) return false;
    if (
        Math.abs((rect.x || 0) - (initRect.x || 0)) > 1 ||
        Math.abs((rect.y || 0) - (initRect.y || 0)) > 1 ||
        Math.abs((rect.w || 0) - (initRect.w || 0)) > 1 ||
        Math.abs((rect.h || 0) - (initRect.h || 0)) > 1
    ) {
        return false;
    }
    const r1 = rect.rotated;
    const r2 = initRect.rotated;
    if (r1 && r2) {
        const angDiff = Math.abs((((r1.angle || 0) - (r2.angle || 0)) % 360 + 540) % 360 - 180);
        if (
            Math.abs((r1.cx || 0) - (r2.cx || 0)) > 0.5 ||
            Math.abs((r1.cy || 0) - (r2.cy || 0)) > 0.5 ||
            Math.abs((r1.w || 0) - (r2.w || 0)) > 0.5 ||
            Math.abs((r1.h || 0) - (r2.h || 0)) > 0.5 ||
            angDiff > 0.05
        ) {
            return false;
        }
    } else if (!!r1 !== !!r2) {
        return false;
    }
    return true;
}

function getSelectedCropIndices(fileData) {
    if (!fileData) return [];
    const rects = fileData.rects || [];
    const raw = (fileData.selectedCropIndices && fileData.selectedCropIndices.size > 0)
        ? Array.from(fileData.selectedCropIndices)
        : (fileData.selectedCropIndex >= 0 ? [fileData.selectedCropIndex] : []);
    return Array.from(new Set(raw.filter(i => i >= 0 && i < rects.length))).sort((a, b) => a - b);
}

function isFileModifiedFromInitial(fileData) {
    if (!fileData || !Array.isArray(fileData.initialRects)) return false;
    const curPad = (fileData.params && typeof fileData.params.padding === 'number') ? fileData.params.padding : 5;
    if (typeof fileData.initialPadding === 'number' && curPad !== fileData.initialPadding) {
        return true;
    }
    const curRects = fileData.rects || [];
    const initRects = fileData.initialRects;
    if (curRects.length !== initRects.length) return true;
    for (let i = 0; i < curRects.length; i++) {
        if (curRects[i]._obbId !== initRects[i]._obbId) return true;
        if (!isRectSameAsInitial(curRects[i], initRects[i])) return true;
    }
    return false;
}

function canResetSelectedCrops(fileData) {
    if (!fileData || !Array.isArray(fileData.initialRects)) return false;
    const initMap = new Map(fileData.initialRects.map(r => [r._obbId, r]));
    const selIndices = getSelectedCropIndices(fileData);
    return selIndices.some(idx => {
        const rect = fileData.rects[idx];
        const initRect = rect && rect._obbId ? initMap.get(rect._obbId) : null;
        return !!initRect && !isRectSameAsInitial(rect, initRect);
    });
}

function updateInspectorActionStates() {
    const fileData = (currentFileId && filesMap[currentFileId]) ? filesMap[currentFileId] : null;
    const fileCount = Object.keys(filesMap).length;

    if (restoreObbBtn) restoreObbBtn.disabled = !fileData || !isFileModifiedFromInitial(fileData);
    if (syncParamsBtn) syncParamsBtn.disabled = !fileData || fileCount <= 1;
    if (resetSelectedCropBtn) resetSelectedCropBtn.disabled = !fileData || !canResetSelectedCrops(fileData);
}

function restoreInitialObbRects(fileId = currentFileId) {
    if (!fileId || !filesMap[fileId]) return;
    const fileData = filesMap[fileId];
    if (!Array.isArray(fileData.initialRects) || !isFileModifiedFromInitial(fileData)) return;

    pushUndoState(fileId);
    fileData.rects = cloneRects(fileData.initialRects);
    if (typeof fileData.initialPadding === 'number') {
        fileData.params.padding = fileData.initialPadding;
        syncInspectorControls(fileData.params);
    }

    fileData.selectedCropIndices = new Set(fileData.rects.length > 0 ? [0] : []);
    fileData.selectedCropIndex = fileData.rects.length > 0 ? 0 : -1;

    updateFileUiAfterRectsChange();
    showToast('已恢复为 OBB 初始识别区域（Ctrl+Z 可撤销）');
    log(`[${fileData.name}] 已恢复为 OBB 初始识别区域 (${fileData.rects.length} 个选框)。`);
}

function resetSelectedCropsToObb(fileId = currentFileId) {
    if (!fileId || !filesMap[fileId]) return;
    const fileData = filesMap[fileId];
    if (!Array.isArray(fileData.initialRects)) return;

    const initMap = new Map(fileData.initialRects.map(r => [r._obbId, r]));
    const selIndices = getSelectedCropIndices(fileData);
    const toReset = selIndices.filter(idx => {
        const rect = fileData.rects[idx];
        const initRect = rect && rect._obbId ? initMap.get(rect._obbId) : null;
        return !!initRect && !isRectSameAsInitial(rect, initRect);
    });
    if (toReset.length === 0) return;

    pushUndoState(fileId);
    toReset.forEach(idx => {
        const initRect = initMap.get(fileData.rects[idx]._obbId);
        fileData.rects[idx] = cloneRects([initRect])[0];
    });

    updateFileUiAfterRectsChange();
    showToast(`已还原 ${toReset.length} 个选中框至 OBB 识别区域`);
    log(`[${fileData.name}] 已将选中的 ${toReset.length} 个裁剪框还原为 OBB 初始识别区域。`);
}

function requestPreview(fileId, skipCropPreviews = false, options = {}) {
    const targetId = fileId || currentFileId;
    if (!sessionId || !targetId || !filesMap[targetId]) return;

    const fileData = filesMap[targetId];

    if (fileData._previewAbort) {
        fileData._previewAbort.abort();
    }
    const abortCtrl = new AbortController();
    fileData._previewAbort = abortCtrl;
    const reqSeq = (++fileData._previewSeq || (fileData._previewSeq = 1));

    const params = {
        session_id: sessionId,
        file_id: targetId,
        ...fileData.params,
        debug_mode: fileData.debugMode || 'original',
        allow_auto_invert: !fileData.detected
    };

    fetch('/api/preview', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(params),
        signal: abortCtrl.signal
    })
    .then(res => res.json())
    .then(data => {
        if (reqSeq !== fileData._previewSeq) return;

        if (data.error) {
            log(`调试识别出错: ${data.error}`);
            return;
        }

        if (options.recordUndo && fileData.detected) {
            pushUndoState(targetId);
        }

        const taggedRects = tagObbRects(data.rects);
        if (data.image_rotated && data.thumbnail) {
            fileData.thumbnail = data.thumbnail;
            fileData._cachedImg = null;
            fileData.rects = cloneRects(taggedRects);
            storeInitialObbBaseline(fileData, taggedRects);
            const fileThumbImg = document.getElementById(`thumb-${targetId}`);
            if (fileThumbImg) fileThumbImg.src = data.thumbnail;
            showToast(`[${fileData.name}] 超过半数切片倒置，已自动翻转大图`, 3500);
        } else if (!fileData.detected || options.replaceClean) {
            fileData.rects = cloneRects(taggedRects);
            storeInitialObbBaseline(fileData, taggedRects);
        } else {
            fileData.rects = mergeRectsPreserveFlip(fileData.rects, taggedRects);
        }
        fileData.debugImgSrc = data.debug_image;
        fileData.detected = true;

        if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();
        const validSel = Array.from(fileData.selectedCropIndices).filter(i => i >= 0 && i < fileData.rects.length);
        fileData.selectedCropIndices = new Set(validSel);
        if (fileData.rects.length > 0 && fileData.selectedCropIndices.size === 0) {
            fileData.selectedCropIndices.add(0);
            fileData.selectedCropIndex = 0;
        } else if (fileData.rects.length === 0) {
            fileData.selectedCropIndex = -1;
        } else {
            fileData.selectedCropIndex = Array.from(fileData.selectedCropIndices)[0];
        }

        const validCount = (fileData.rects || []).filter(r => !r.excluded).length;
        const badge = document.getElementById(`badge-${targetId}`);
        if (badge) badge.innerText = validCount;

        drawCanvas(targetId);
        if (!skipCropPreviews) renderCropPreviews(targetId);

        updateBatchSummary();
        updateInspectorActionStates();
        scheduleAutoSaveState();
        if (options.notify) {
            showToast(`重新检测完成，检出 ${validCount} 个区域（Ctrl+Z 可撤销）`);
        }
    })
    .catch(err => {
        if (err.name === 'AbortError') return;
        log(`获取预览数据失败: ${err}`);
    });
}

function silentRequestPreview(fileId) {
    if (!sessionId || !filesMap[fileId]) return Promise.resolve();
    const fileData = filesMap[fileId];
    const params = {
        session_id: sessionId,
        file_id: fileId,
        ...fileData.params,
        debug_mode: 'original',
        allow_auto_invert: !fileData.detected
    };

    return fetch('/api/preview', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(params)
    })
    .then(res => res.json())
    .then(data => {
        if (!data.error) {
            const taggedRects = tagObbRects(data.rects);
            if (data.image_rotated && data.thumbnail) {
                fileData.thumbnail = data.thumbnail;
                fileData._cachedImg = null;
                fileData.rects = cloneRects(taggedRects);
                const fileThumbImg = document.getElementById(`thumb-${fileId}`);
                if (fileThumbImg) fileThumbImg.src = data.thumbnail;
                showToast(`[${fileData.name}] 超过半数切片倒置，已自动翻转大图`, 3500);
            } else {
                fileData.rects = cloneRects(taggedRects);
            }
            storeInitialObbBaseline(fileData, taggedRects);
            fileData.debugImgSrc = null;
            fileData.detected = true;
            fileData.selectedCropIndices = new Set(fileData.rects.length > 0 ? [0] : []);
            fileData.selectedCropIndex = fileData.rects.length > 0 ? 0 : -1;

            const badge = document.getElementById(`badge-${fileId}`);
            if (badge) badge.innerText = fileData.rects.length;

            drawCanvas(fileId);
            renderCropPreviews(fileId);

            updateBatchSummary();
            updateInspectorActionStates();
            scheduleAutoSaveState();
            log(`[${fileData.name}] 检出有效子图数: ${fileData.rects.length}`);
        }
    });
}

function buildCropPreviewDataUrl(sourceImg, rect, autoRotate, bgType = 'light') {
    const canvas = document.createElement('canvas');
    const ctx = canvas.getContext('2d');
    const bg = '#ffffff';

    if (autoRotate && rect.rotated) {
        let cx = rect.rotated.cx;
        let cy = rect.rotated.cy;
        let rw = rect.rotated.w;
        let rh = rect.rotated.h;
        let angle = rect.rotated.angle;
        if (rw < rh) {
            angle += 90;
            const tmp = rw;
            rw = rh;
            rh = tmp;
        }
        const outW = Math.max(1, Math.round(rw));
        const outH = Math.max(1, Math.round(rh));
        canvas.width = outW;
        canvas.height = outH;
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, outW, outH);
        ctx.translate(outW / 2, outH / 2);
        ctx.rotate((-angle * Math.PI) / 180);
        ctx.drawImage(sourceImg, -cx, -cy);
    } else {
        const w = Math.max(1, Math.round(rect.w));
        const h = Math.max(1, Math.round(rect.h));
        canvas.width = w;
        canvas.height = h;
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, w, h);
        ctx.drawImage(sourceImg, rect.x, rect.y, rect.w, rect.h, 0, 0, w, h);
    }

    return applyOrientToCanvas(canvas, getRectOrient(rect));
}

function getRectOrient(rect) {
    if (typeof rect.orient === 'number') return ((rect.orient % 360) + 360) % 360;
    if (rect.flip180) return 180;
    return 0;
}

function applyOrientToCanvas(sourceCanvas, orient) {
    const deg = ((orient % 360) + 360) % 360;
    if (!deg) return sourceCanvas.toDataURL('image/jpeg', 0.85);

    const out = document.createElement('canvas');
    if (deg === 90 || deg === 270) {
        out.width = sourceCanvas.height;
        out.height = sourceCanvas.width;
    } else {
        out.width = sourceCanvas.width;
        out.height = sourceCanvas.height;
    }
    const ctx = out.getContext('2d');
    ctx.translate(out.width / 2, out.height / 2);
    ctx.rotate((deg * Math.PI) / 180);
    ctx.drawImage(sourceCanvas, -sourceCanvas.width / 2, -sourceCanvas.height / 2);
    return out.toDataURL('image/jpeg', 0.85);
}

function formatOrientLabel(orient) {
    const deg = ((orient % 360) + 360) % 360;
    return deg ? `${deg}°` : '';
}

function updateCropSelectionVisuals(targetFileId) {
    const fileId = targetFileId || currentFileId;
    if (!fileId || !filesMap[fileId] || fileId !== currentFileId) return;
    const fileData = filesMap[fileId];
    const rects = fileData.rects || [];
    if (!mainCropStrip) return;

    const items = mainCropStrip.querySelectorAll('.crop-preview-item');
    if (items.length !== rects.length) {
        renderCropPreviews(fileId);
        return;
    }

    const selIndices = fileData.selectedCropIndices || new Set();
    items.forEach((item, idx) => {
        const rect = rects[idx];
        const isSelected = selIndices.has(idx);
        const isExcluded = !!(rect && rect.excluded);
        item.classList.toggle('selected', isSelected);
        item.classList.toggle('excluded', isExcluded);
    });
}

function renderCropPreviews(targetFileId) {
    const fileId = targetFileId || currentFileId;
    if (!fileId || !filesMap[fileId] || fileId !== currentFileId) return;
    const fileData = filesMap[fileId];
    const rects = fileData.rects || [];

    if (!mainCropStrip) return;

    if (rects.length === 0) {
        mainCropStrip.innerHTML = '<div class="empty-hint">暂无检出子图</div>';
        return;
    }

    const selIndices = fileData.selectedCropIndices || new Set();

    const img = new Image();
    img.onload = () => {
        if (fileId !== currentFileId) return;
        const autoRotate = !!fileData.params.auto_rotate;
        const newItems = [];

        rects.forEach((rect, index) => {
            const isSelected = selIndices.has(index);
            const isExcluded = !!rect.excluded;
            const orient = getRectOrient(rect);
            const orientLabel = formatOrientLabel(orient);
            const src = buildCropPreviewDataUrl(img, rect, autoRotate, fileData.params.bg_type);

            const item = document.createElement('div');
            item.className = 'crop-preview-item' + (isSelected ? ' selected' : '') + (isExcluded ? ' excluded' : '');
            item.draggable = false;
            item.innerHTML = `
                <img alt="crop ${index + 1}" src="${src}" draggable="false">
                <span class="crop-label" style="${isExcluded ? 'color: var(--danger); font-weight: 600;' : ''}">${isExcluded ? '[排] ' : ''}#${index + 1}${orientLabel ? ` · ${orientLabel}` : ''}</span>
            `;
            item.addEventListener('click', (e) => {
                e.stopPropagation();
                if (e.shiftKey && !e.ctrlKey && !e.metaKey) {
                    selectCropRange(index);
                } else {
                    selectCrop(index, e.ctrlKey || e.metaKey);
                }
            });

            newItems.push(item);
        });

        if (mainCropStrip.replaceChildren) {
            mainCropStrip.replaceChildren(...newItems);
        } else {
            mainCropStrip.innerHTML = '';
            newItems.forEach(el => mainCropStrip.appendChild(el));
        }
    };
    img.src = fileData.thumbnail;
}

function selectCrop(index, isMulti = false) {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    if (!fileData.rects[index]) return;

    if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();

    if (isMulti) {
        if (fileData.selectedCropIndices.has(index)) {
            fileData.selectedCropIndices.delete(index);
            const remaining = Array.from(fileData.selectedCropIndices);
            fileData.selectedCropIndex = remaining.length > 0 ? remaining[remaining.length - 1] : -1;
        } else {
            fileData.selectedCropIndices.add(index);
            fileData.selectedCropIndex = index;
        }
    } else {
        fileData.selectedCropIndices.clear();
        fileData.selectedCropIndices.add(index);
        fileData.selectedCropIndex = index;
    }

    const cardMultiBadge = document.getElementById(`multiCountBadge-${currentFileId}`);
    if (cardMultiBadge) cardMultiBadge.innerText = `已选 ${fileData.selectedCropIndices.size} 个`;

    drawCanvas(currentFileId);
    updateCropSelectionVisuals(currentFileId);
    updateInspectorActionStates();
}

function selectCropRange(endIndex) {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const rects = fileData.rects || [];
    if (endIndex < 0 || endIndex >= rects.length) return;
    const anchor = (fileData.selectedCropIndex >= 0 && fileData.selectedCropIndex < rects.length)
        ? fileData.selectedCropIndex
        : endIndex;
    const start = Math.min(anchor, endIndex);
    const end = Math.max(anchor, endIndex);
    if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();
    fileData.selectedCropIndices.clear();
    for (let i = start; i <= end; i++) {
        fileData.selectedCropIndices.add(i);
    }
    fileData.selectedCropIndex = endIndex;
    drawCanvas(currentFileId);
    updateCropSelectionVisuals(currentFileId);
    updateInspectorActionStates();
}

function deselectAllCrops() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    if (!fileData.selectedCropIndices || (fileData.selectedCropIndices.size === 0 && fileData.selectedCropIndex === -1)) return;
    fileData.selectedCropIndices.clear();
    fileData.selectedCropIndex = -1;
    drawCanvas(currentFileId);
    updateCropSelectionVisuals(currentFileId);
    updateInspectorActionStates();
}

function cycleSelectedCrop(delta) {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const rects = fileData.rects || [];
    if (rects.length === 0) return;
    let nextIdx;
    if (fileData.selectedCropIndex < 0 || fileData.selectedCropIndex >= rects.length) {
        nextIdx = delta >= 0 ? 0 : rects.length - 1;
    } else {
        nextIdx = (fileData.selectedCropIndex + delta + rects.length) % rects.length;
    }
    selectCrop(nextIdx, false);
}

function duplicateSelectedCrops() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    flushPendingNudge();
    const fileData = filesMap[currentFileId];
    const selIndices = getSelectedCropIndices(fileData);
    if (selIndices.length === 0) return;

    pushUndoState(currentFileId);
    const newIndices = [];
    const offset = 20;
    const maxW = fileData.width || 10000;
    const maxH = fileData.height || 10000;

    selIndices.forEach(idx => {
        const src = fileData.rects[idx];
        if (!src) return;
        const copy = JSON.parse(JSON.stringify(src));
        delete copy._obbId;
        const hInfo = getTransformHandles(copy);
        const nextCx = Math.min(maxW - 10, hInfo.cx + offset);
        const nextCy = Math.min(maxH - 10, hInfo.cy + offset);
        updateRectFromParams(copy, nextCx, nextCy, hInfo.w, hInfo.h, hInfo.angle);
        fileData.rects.push(copy);
        newIndices.push(fileData.rects.length - 1);
    });

    fileData.selectedCropIndices = new Set(newIndices);
    fileData.selectedCropIndex = newIndices[newIndices.length - 1];
    updateFileUiAfterRectsChange();
    showToast(`已复制 ${newIndices.length} 个选框 (Ctrl+J)`);
    log(`[${fileData.name}] 已复制 ${newIndices.length} 个选框。`);
}

const MAX_UNDO_STACK = 40;

function createSnapshot(fileId) {
    const fileData = filesMap[fileId];
    if (!fileData) return null;
    return {
        rects: JSON.parse(JSON.stringify(fileData.rects || [])),
        selectedCropIndex: fileData.selectedCropIndex,
        selectedCropIndices: Array.from(fileData.selectedCropIndices || []),
        padding: (fileData.params && typeof fileData.params.padding === 'number') ? fileData.params.padding : 5
    };
}

function pushUndoState(fileId, snapshot) {
    const fileData = filesMap[fileId];
    if (!fileData) return;
    if (!fileData.undoStack) fileData.undoStack = [];
    const snap = snapshot || createSnapshot(fileId);
    if (!snap) return;

    fileData.undoStack.push(snap);
    if (fileData.undoStack.length > MAX_UNDO_STACK) {
        fileData.undoStack.shift();
    }
    fileData.redoStack = [];
    if (fileId === currentFileId) {
        updateInspectorActionStates();
    }
}

function undo() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    flushPendingNudge();
    const fileData = filesMap[currentFileId];
    if (!fileData.undoStack || fileData.undoStack.length === 0) {
        log(`[${fileData.name}] 无可撤销操作`);
        return;
    }

    const currentSnap = createSnapshot(currentFileId);
    if (!fileData.redoStack) fileData.redoStack = [];
    fileData.redoStack.push(currentSnap);

    const prevState = fileData.undoStack.pop();
    fileData.rects = JSON.parse(JSON.stringify(prevState.rects || []));
    if (typeof prevState.padding === 'number') {
        fileData.params.padding = prevState.padding;
        syncInspectorControls(fileData.params);
    }
    const validPrevIndices = (prevState.selectedCropIndices || (prevState.selectedCropIndex >= 0 ? [prevState.selectedCropIndex] : []))
        .filter(i => i >= 0 && i < fileData.rects.length);
    fileData.selectedCropIndices = new Set(validPrevIndices);
    fileData.selectedCropIndex = (fileData.selectedCropIndices.size > 0)
        ? Array.from(fileData.selectedCropIndices)[0]
        : (fileData.rects.length > 0 ? 0 : -1);

    updateFileUiAfterRectsChange();
    log(`[${fileData.name}] 撤销操作 (Ctrl+Z)`);
}

function redo() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    flushPendingNudge();
    const fileData = filesMap[currentFileId];
    if (!fileData.redoStack || fileData.redoStack.length === 0) {
        log(`[${fileData.name}] 无可重做操作`);
        return;
    }

    const currentSnap = createSnapshot(currentFileId);
    if (!fileData.undoStack) fileData.undoStack = [];
    fileData.undoStack.push(currentSnap);

    const nextState = fileData.redoStack.pop();
    fileData.rects = JSON.parse(JSON.stringify(nextState.rects || []));
    if (typeof nextState.padding === 'number') {
        fileData.params.padding = nextState.padding;
        syncInspectorControls(fileData.params);
    }
    const validNextIndices = (nextState.selectedCropIndices || (nextState.selectedCropIndex >= 0 ? [nextState.selectedCropIndex] : []))
        .filter(i => i >= 0 && i < fileData.rects.length);
    fileData.selectedCropIndices = new Set(validNextIndices);
    fileData.selectedCropIndex = (fileData.selectedCropIndices.size > 0)
        ? Array.from(fileData.selectedCropIndices)[0]
        : (fileData.rects.length > 0 ? 0 : -1);

    updateFileUiAfterRectsChange();
    log(`[${fileData.name}] 重做操作 (Ctrl+Y)`);
}

function updateFileUiAfterRectsChange() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];

    const validCount = (fileData.rects || []).filter(r => !r.excluded).length;
    const badge = document.getElementById(`badge-${currentFileId}`);
    if (badge) badge.innerText = validCount;

    updateBatchSummary();
    updateInspectorActionStates();
    drawCanvas(currentFileId);
    renderCropPreviews(currentFileId);
    scheduleAutoSaveState();
}

function deleteSelectedCrop() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const rects = fileData.rects || [];
    if (rects.length === 0) return;

    const selIndices = fileData.selectedCropIndices && fileData.selectedCropIndices.size > 0
        ? Array.from(fileData.selectedCropIndices)
        : [fileData.selectedCropIndex];

    const validIndices = selIndices.filter(i => i >= 0 && i < rects.length).sort((a, b) => b - a);
    if (validIndices.length === 0) return;

    pushUndoState(currentFileId);

    validIndices.forEach(idx => {
        rects.splice(idx, 1);
    });

    fileData.selectedCropIndices.clear();
    if (rects.length > 0) {
        fileData.selectedCropIndex = Math.min(validIndices[validIndices.length - 1], rects.length - 1);
        fileData.selectedCropIndices.add(fileData.selectedCropIndex);
    } else {
        fileData.selectedCropIndex = -1;
    }

    updateFileUiAfterRectsChange();
    log(`[${fileData.name}] 删除 ${validIndices.length} 个选框，当前剩余 ${rects.length} 张。`);
}

function selectAllCrops() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const rects = fileData.rects || [];

    if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();
    fileData.selectedCropIndices.clear();

    rects.forEach((_, idx) => fileData.selectedCropIndices.add(idx));
    fileData.selectedCropIndex = rects.length > 0 ? 0 : -1;

    updateFileUiAfterRectsChange();
    log(`[${fileData.name}] 已全选所有 ${rects.length} 个选框。`);
}

function mergeSelectedCrops() {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const rects = fileData.rects || [];

    const selIndices = Array.from(fileData.selectedCropIndices || []).sort((a, b) => a - b);
    if (selIndices.length < 2) {
        log(`[${fileData.name}] 请按住 Ctrl 至少选择 2 个框后再执行合并。`);
        return;
    }

    pushUndoState(currentFileId);

    const targetRects = selIndices.map(i => rects[i]);
    let allPoints = [];
    targetRects.forEach(r => {
        const hInfo = getTransformHandles(r);
        allPoints.push(...hInfo.corners);
    });

    const xs = allPoints.map(p => p[0]);
    const ys = allPoints.map(p => p[1]);
    const minX = Math.min(...xs);
    const maxX = Math.max(...xs);
    const minY = Math.min(...ys);
    const maxY = Math.max(...ys);

    const cx = (minX + maxX) / 2;
    const cy = (minY + maxY) / 2;
    const w = maxX - minX;
    const h = maxY - minY;

    const mergedRect = {
        x: Math.round(minX),
        y: Math.round(minY),
        w: Math.round(w),
        h: Math.round(h),
        orient: 0,
        excluded: false,
        rotated: {
            cx: Math.round(cx),
            cy: Math.round(cy),
            w: Math.round(w),
            h: Math.round(h),
            angle: 0,
            points: computeBoxPoints(cx, cy, w, h, 0)
        }
    };

    for (let i = selIndices.length - 1; i >= 0; i--) {
        rects.splice(selIndices[i], 1);
    }

    rects.push(mergedRect);
    fileData.selectedCropIndices.clear();
    fileData.selectedCropIndex = rects.length - 1;
    fileData.selectedCropIndices.add(fileData.selectedCropIndex);

    updateFileUiAfterRectsChange();
    log(`[${fileData.name}] 成功合并 ${selIndices.length} 个框为一个新裁剪框。`);
}

function updateRectBoundingBox(rect) {
    if (!rect.rotated || !rect.rotated.points) return;
    const xs = rect.rotated.points.map(p => p[0]);
    const ys = rect.rotated.points.map(p => p[1]);
    const minX = Math.min(...xs);
    const maxX = Math.max(...xs);
    const minY = Math.min(...ys);
    const maxY = Math.max(...ys);
    rect.x = Math.max(0, Math.round(minX));
    rect.y = Math.max(0, Math.round(minY));
    rect.w = Math.round(maxX - minX);
    rect.h = Math.round(maxY - minY);
}

// 自由变换与手动操作状态管理器
let transformState = {
    mode: 'none',
    handleIndex: -1,
    startX: 0,
    startY: 0,
    currentX: 0,
    currentY: 0,
    rectIndex: -1,
    initialHandles: null,
    initialMultiRects: null,
    pendingSnapshot: null,
    hasModified: false
};

function computeBoxPoints(cx, cy, w, h, angle) {
    const rad = (angle * Math.PI) / 180.0;
    const b = Math.cos(rad) * 0.5;
    const a = Math.sin(rad) * 0.5;
    const p0 = [cx - a * h - b * w, cy + b * h - a * w];
    const p1 = [cx + a * h - b * w, cy - b * h - a * w];
    const p2 = [2 * cx - p0[0], 2 * cy - p0[1]];
    const p3 = [2 * cx - p1[0], 2 * cy - p1[1]];
    return [
        [Math.round(p0[0]), Math.round(p0[1])],
        [Math.round(p1[0]), Math.round(p1[1])],
        [Math.round(p2[0]), Math.round(p2[1])],
        [Math.round(p3[0]), Math.round(p3[1])]
    ];
}

function applyPaddingDelta(fileId, delta) {
    if (!delta || !filesMap[fileId]) return;
    const fileData = filesMap[fileId];
    const rects = fileData.rects || [];
    if (rects.length === 0) return;

    rects.forEach(rect => {
        if (rect.rotated && rect.rotated.points) {
            const rot = rect.rotated;
            rot.w = Math.max(8, rot.w + 2 * delta);
            rot.h = Math.max(8, rot.h + 2 * delta);
            rot.points = computeBoxPoints(rot.cx, rot.cy, rot.w, rot.h, rot.angle || 0);
            const xs = rot.points.map(p => p[0]);
            const ys = rot.points.map(p => p[1]);
            const minX = Math.min(...xs);
            const minY = Math.min(...ys);
            rect.x = Math.max(0, minX);
            rect.y = Math.max(0, minY);
            rect.w = Math.max(...xs) - minX;
            rect.h = Math.max(...ys) - minY;
        } else {
            rect.x = Math.max(0, rect.x - delta);
            rect.y = Math.max(0, rect.y - delta);
            rect.w = Math.max(8, rect.w + 2 * delta);
            rect.h = Math.max(8, rect.h + 2 * delta);
        }
    });

    drawCanvas(fileId);
    renderCropPreviews(fileId);
}

function getTransformHandles(rect) {
    let rot = rect.rotated;
    if (!rot || !rot.points) {
        const cx = rect.x + rect.w / 2;
        const cy = rect.y + rect.h / 2;
        const w = rect.w;
        const h = rect.h;
        const angle = 0;
        rot = { cx, cy, w, h, angle, points: computeBoxPoints(cx, cy, w, h, angle) };
        rect.rotated = rot;
    }
    const cx = rot.cx;
    const cy = rot.cy;
    const w = Math.max(10, rot.w);
    const h = Math.max(10, rot.h);
    const angle = rot.angle || 0;
    const [p0, p1, p2, p3] = rot.points;

    const m01 = [(p0[0] + p1[0]) / 2, (p0[1] + p1[1]) / 2];
    const m12 = [(p1[0] + p2[0]) / 2, (p1[1] + p2[1]) / 2];
    const m23 = [(p2[0] + p3[0]) / 2, (p2[1] + p3[1]) / 2];
    const m30 = [(p3[0] + p0[0]) / 2, (p3[1] + p0[1]) / 2];

    const lenW = Math.hypot(p3[0] - p0[0], p3[1] - p0[1]) || w;
    const lenH = Math.hypot(p1[0] - p0[0], p1[1] - p0[1]) || h;

    return {
        cx, cy, w, h, angle,
        corners: [p0, p1, p2, p3],
        handles: [p0, p1, p2, p3, m01, m12, m23, m30],
        u_w: [(p3[0] - p0[0]) / lenW, (p3[1] - p0[1]) / lenW],
        u_h: [(p1[0] - p0[0]) / lenH, (p1[1] - p0[1]) / lenH]
    };
}

function updateRectFromParams(rect, cx, cy, w, h, angle) {
    w = Math.max(15, Math.round(w));
    h = Math.max(15, Math.round(h));
    cx = Math.round(cx);
    cy = Math.round(cy);
    angle = Math.round(angle * 10) / 10;
    const points = computeBoxPoints(cx, cy, w, h, angle);
    rect.rotated = { cx, cy, w, h, angle, points };

    const xs = points.map(p => p[0]);
    const ys = points.map(p => p[1]);
    const minX = Math.min(...xs);
    const maxX = Math.max(...xs);
    const minY = Math.min(...ys);
    const maxY = Math.max(...ys);
    rect.x = Math.max(0, Math.round(minX));
    rect.y = Math.max(0, Math.round(minY));
    rect.w = Math.round(maxX - minX);
    rect.h = Math.round(maxY - minY);
}

function getCanvasCoords(canvas, e) {
    const r = canvas.getBoundingClientRect();
    return {
        x: (e.clientX - r.left - viewX) / (viewScale || 1),
        y: (e.clientY - r.top - viewY) / (viewScale || 1)
    };
}

function fitMainCanvasSize() {
    if (!mainCanvas || !canvasBox) return null;
    const rect = canvasBox.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const dpr = window.devicePixelRatio || 1;
    const targetW = Math.max(1, Math.floor(rect.width * dpr));
    const targetH = Math.max(1, Math.floor(rect.height * dpr));
    if (mainCanvas.width !== targetW || mainCanvas.height !== targetH) {
        mainCanvas.width = targetW;
        mainCanvas.height = targetH;
    }
    const ctx = mainCanvas.getContext('2d');
    if (ctx) {
        ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
    return rect;
}

function updateZoomLabel() {
    if (zoomLevelBtn) {
        zoomLevelBtn.textContent = `${Math.round((viewScale || 1) * 100)}%`;
    }
}

function setCanvasZoomCentered(targetScale) {
    if (!currentFileId || !filesMap[currentFileId] || !canvasBox) return;
    const rect = canvasBox.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const nextScale = Math.max(0.05, Math.min(20, targetScale));
    const cx = rect.width / 2;
    const cy = rect.height / 2;
    viewX = cx - (cx - viewX) * (nextScale / (viewScale || 1));
    viewY = cy - (cy - viewY) * (nextScale / (viewScale || 1));
    viewScale = nextScale;
    viewIsAutoFit = false;
    drawCanvas(currentFileId);
}

function zoomCanvasBy(factor) {
    setCanvasZoomCentered((viewScale || 1) * factor);
}

function resetCanvasView(img) {
    if (!img || !canvasBox) return;
    const rect = canvasBox.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const pad = 18;
    const sx = (rect.width - pad * 2) / img.width;
    const sy = (rect.height - pad * 2) / img.height;
    viewScale = Math.max(0.05, Math.min(sx, sy));
    viewX = (rect.width - img.width * viewScale) / 2;
    viewY = (rect.height - img.height * viewScale) / 2;
    viewIsAutoFit = true;
    updateZoomLabel();
}

function getEdgeSnap(x, y) {
    return { x, y, snapped: false };
}

function getRotateCursor() {
    return 'grab';
}

let activeCanvas = mainCanvas;

function hitTest(mx, my, fileId, canvas) {
    const fid = fileId || currentFileId;
    if (!fid || !filesMap[fid]) return { type: 'empty' };
    const fileData = filesMap[fid];
    const rects = fileData.rects || [];

    const s = viewScale || 1;
    const handleRadius = 12 / s;
    const rotateMargin = 28 / s;

    // 优先检测所有已选中框（主选框最先），保证多选时每个选中框的控制手柄与旋转区都可交互
    const selSet = fileData.selectedCropIndices || new Set();
    const selectedOrder = [];
    if (fileData.selectedCropIndex >= 0 && fileData.selectedCropIndex < rects.length && selSet.has(fileData.selectedCropIndex)) {
        selectedOrder.push(fileData.selectedCropIndex);
    }
    Array.from(selSet).reverse().forEach(idx => {
        if (idx >= 0 && idx < rects.length && !selectedOrder.includes(idx)) {
            selectedOrder.push(idx);
        }
    });

    const selectedInfos = selectedOrder.map(idx => ({ idx, info: getTransformHandles(rects[idx]) }));

    // 1. 优先命中任意选中框的 8 个控制手柄
    for (const { idx, info } of selectedInfos) {
        for (let i = 0; i < 8; i++) {
            const hp = info.handles[i];
            if (Math.hypot(mx - hp[0], my - hp[1]) <= handleRadius) {
                return { type: 'handle', index: i, info, rectIndex: idx };
            }
        }
    }

    // 2. 命中任意选中框内部（优先于相邻选中框的旋转外圈）
    for (const { idx, info } of selectedInfos) {
        const dx = mx - info.cx;
        const dy = my - info.cy;
        const lx = dx * info.u_w[0] + dy * info.u_w[1];
        const ly = dx * info.u_h[0] + dy * info.u_h[1];
        if (Math.abs(lx) <= info.w / 2 && Math.abs(ly) <= info.h / 2) {
            return { type: 'inside', info, rectIndex: idx };
        }
    }

    // 3. 命中任意选中框的旋转外圈
    for (const { idx, info } of selectedInfos) {
        const dx = mx - info.cx;
        const dy = my - info.cy;
        const lx = dx * info.u_w[0] + dy * info.u_w[1];
        const ly = dx * info.u_h[0] + dy * info.u_h[1];
        const distOutsideX = Math.max(0, Math.abs(lx) - info.w / 2);
        const distOutsideY = Math.max(0, Math.abs(ly) - info.h / 2);
        if (Math.hypot(distOutsideX, distOutsideY) <= rotateMargin) {
            return { type: 'rotate', info, rectIndex: idx, cx: info.cx, cy: info.cy };
        }
    }

    // 4. 命中未选中的其他框
    for (let idx = rects.length - 1; idx >= 0; idx--) {
        if (selSet.has(idx)) continue;
        const rInfo = getTransformHandles(rects[idx]);
        const dx = mx - rInfo.cx;
        const dy = my - rInfo.cy;
        const lx = dx * rInfo.u_w[0] + dy * rInfo.u_w[1];
        const ly = dx * rInfo.u_h[0] + dy * rInfo.u_h[1];
        if (Math.abs(lx) <= rInfo.w / 2 && Math.abs(ly) <= rInfo.h / 2) {
            return { type: 'other_rect', rectIndex: idx };
        }
    }

    return { type: 'empty' };
}

function getHandleCursor(info, handleIndex) {
    if (!info) return 'default';
    let rad = 0;
    if (handleIndex === 0 || handleIndex === 2) {
        rad = Math.atan2(info.corners[2][1] - info.corners[0][1], info.corners[2][0] - info.corners[0][0]);
    } else if (handleIndex === 1 || handleIndex === 3) {
        rad = Math.atan2(info.corners[3][1] - info.corners[1][1], info.corners[3][0] - info.corners[1][0]);
    } else if (handleIndex === 4 || handleIndex === 6) {
        rad = Math.atan2(info.u_w[1], info.u_w[0]);
    } else if (handleIndex === 5 || handleIndex === 7) {
        rad = Math.atan2(info.u_h[1], info.u_h[0]);
    }

    let deg = (rad * 180 / Math.PI) % 180;
    if (deg < 0) deg += 180;

    if (deg >= 22.5 && deg < 67.5) return 'nwse-resize';
    if (deg >= 67.5 && deg < 112.5) return 'ns-resize';
    if (deg >= 112.5 && deg < 157.5) return 'nesw-resize';
    return 'ew-resize';
}

function handleCanvasMouseDown(e, fileId, canvas) {
    if (e.button !== 0 || !filesMap[fileId]) return;
    flushPendingNudge();
    const fileData = filesMap[fileId];
    const { x, y } = getCanvasCoords(canvas, e);
    const hit = hitTest(x, y, fileId, canvas);
    const pendingSnapshot = createSnapshot(fileId);

    const isCtrl = e.ctrlKey || e.metaKey;
    const isShift = e.shiftKey;
    const isAlt = e.altKey;

    if (document.activeElement && document.activeElement.blur && document.activeElement !== document.body) {
        document.activeElement.blur();
    }

    if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();

    // 1. Alt + 拖动（非手柄处）：新建排除区；点在手柄上按 Alt 留给中心对称缩放
    if (isAlt && hit.type !== 'handle') {
        e.preventDefault();
        transformState = {
            mode: 'drawing_new',
            drawType: 'exclude',
            startX: x,
            startY: y,
            currentX: x,
            currentY: y,
            pendingSnapshot,
            hasModified: false
        };
        return;
    }

    // 2. Ctrl + 点击已有框：切换多选；Ctrl + 空白区拖动：新建有效选框
    if (isCtrl) {
        e.preventDefault();
        if (hit.type === 'inside' || hit.type === 'other_rect') {
            const clickedIdx = hit.rectIndex;
            if (fileData.selectedCropIndices.has(clickedIdx)) {
                fileData.selectedCropIndices.delete(clickedIdx);
                const remaining = Array.from(fileData.selectedCropIndices);
                fileData.selectedCropIndex = remaining.length > 0 ? remaining[remaining.length - 1] : -1;
            } else {
                fileData.selectedCropIndices.add(clickedIdx);
                fileData.selectedCropIndex = clickedIdx;
            }
            drawCanvas(fileId);
            updateCropSelectionVisuals(fileId);
            updateInspectorActionStates();
            transformState = { mode: 'none' };
            return;
        }

        if (fileData.selectedCropIndices.size > 0) {
            fileData.selectedCropIndices.clear();
            fileData.selectedCropIndex = -1;
            drawCanvas(fileId);
            updateCropSelectionVisuals(fileId);
            updateInspectorActionStates();
        }
        transformState = {
            mode: 'drawing_new',
            drawType: 'include',
            startX: x,
            startY: y,
            currentX: x,
            currentY: y,
            pendingSnapshot,
            hasModified: false
        };
        return;
    }

    // 3. 正常操作：调节控制点、旋转手柄、移动已有框、空白区左键平移画布
    if (hit.type === 'handle') {
        e.preventDefault();
        fileData.selectedCropIndex = hit.rectIndex;
        transformState = {
            mode: 'resizing',
            handleIndex: hit.index,
            startX: x,
            startY: y,
            rectIndex: hit.rectIndex,
            initialHandles: hit.info,
            pendingSnapshot,
            hasModified: false
        };
    } else if (hit.type === 'rotate') {
        e.preventDefault();
        fileData.selectedCropIndex = hit.rectIndex;
        transformState = {
            mode: 'rotating',
            startX: x,
            startY: y,
            rectIndex: hit.rectIndex,
            initialHandles: hit.info,
            pendingSnapshot,
            hasModified: false
        };
    } else if (hit.type === 'inside' || hit.type === 'other_rect') {
        e.preventDefault();
        const clickedIdx = hit.rectIndex;
        let pendingSingleSelectIdx = -1;

        if (!fileData.selectedCropIndices.has(clickedIdx)) {
            fileData.selectedCropIndices.clear();
            fileData.selectedCropIndices.add(clickedIdx);
            fileData.selectedCropIndex = clickedIdx;
        } else {
            fileData.selectedCropIndex = clickedIdx;
            if (fileData.selectedCropIndices.size > 1) {
                pendingSingleSelectIdx = clickedIdx;
            }
        }

        drawCanvas(fileId);
        updateCropSelectionVisuals(fileId);
        updateInspectorActionStates();

        const initialMulti = {};
        fileData.selectedCropIndices.forEach(idx => {
            if (fileData.rects[idx]) {
                const rInfo = getTransformHandles(fileData.rects[idx]);
                initialMulti[idx] = { cx: rInfo.cx, cy: rInfo.cy, w: rInfo.w, h: rInfo.h, angle: rInfo.angle };
            }
        });

        transformState = {
            mode: 'moving',
            startX: x,
            startY: y,
            rectIndex: fileData.selectedCropIndex,
            initialHandles: getTransformHandles(fileData.rects[fileData.selectedCropIndex]),
            initialMultiRects: initialMulti,
            pendingSingleSelectIdx,
            pendingSnapshot,
            hasModified: false
        };
    } else if (hit.type === 'empty') {
        if (isShift) {
            e.preventDefault();
            transformState = {
                mode: 'marquee_select',
                startX: x,
                startY: y,
                currentX: x,
                currentY: y,
                pendingSnapshot,
                hasModified: false
            };
        } else {
            // 无修饰键左键拖动非框体区：平移画布；若仅单击未拖动则取消选中
            e.preventDefault();
            transformState = {
                mode: 'pan',
                startClientX: e.clientX,
                startClientY: e.clientY,
                startViewX: viewX,
                startViewY: viewY,
                deselectOnClick: true,
                hasMoved: false
            };
            canvas.style.cursor = 'grabbing';
        }
    }
}

function bindCanvasEvents(canvas) {
    if (!canvas || canvas._hasBound) return;
    canvas._hasBound = true;

    canvas.addEventListener('contextmenu', (e) => e.preventDefault());
    canvas.addEventListener('auxclick', (e) => {
        if (e.button === 1) e.preventDefault();
    });

    canvas.addEventListener('wheel', (e) => {
        if (!currentFileId || !filesMap[currentFileId]) return;
        const img = filesMap[currentFileId]._cachedImg;
        if (!img) return;
        e.preventDefault();
        const rect = canvas.getBoundingClientRect();
        const sx = e.clientX - rect.left;
        const sy = e.clientY - rect.top;
        const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
        const nextScale = Math.max(0.05, Math.min(20, viewScale * factor));
        viewX = sx - (sx - viewX) * (nextScale / viewScale);
        viewY = sy - (sy - viewY) * (nextScale / viewScale);
        viewScale = nextScale;
        viewIsAutoFit = false;
        drawCanvas(currentFileId);
    }, { passive: false });

    canvas.addEventListener('mousedown', (e) => {
        if (!currentFileId || !filesMap[currentFileId]) return;
        activeCanvas = canvas;

        if (e.button === 1 || e.button === 2 || (e.button === 0 && isSpaceDown)) {
            e.preventDefault();
            viewIsAutoFit = false;
            transformState = {
                mode: 'pan',
                startClientX: e.clientX,
                startClientY: e.clientY,
                startViewX: viewX,
                startViewY: viewY
            };
            canvas.style.cursor = 'grabbing';
            return;
        }
        if (e.button !== 0) return;

        handleCanvasMouseDown(e, currentFileId, canvas);
    });

    canvas.addEventListener('mousemove', (e) => {
        if (!currentFileId || !filesMap[currentFileId]) return;
        if (isSpaceDown && transformState.mode === 'none') {
            canvas.style.cursor = 'grab';
            return;
        }
        const { x, y } = getCanvasCoords(canvas, e);

        if (transformState.mode === 'none') {
            const hit = hitTest(x, y, currentFileId, canvas);
            if (hit.type === 'handle') {
                canvas.style.cursor = getHandleCursor(hit.info, hit.index);
            } else if (e.altKey) {
                canvas.style.cursor = 'crosshair';
            } else if (e.ctrlKey || e.metaKey) {
                canvas.style.cursor = (hit.type === 'inside' || hit.type === 'other_rect') ? 'pointer' : 'crosshair';
            } else if (hit.type === 'rotate') {
                canvas.style.cursor = getRotateCursor();
            } else if (hit.type === 'inside' || hit.type === 'other_rect') {
                canvas.style.cursor = 'move';
            } else {
                canvas.style.cursor = e.shiftKey ? 'crosshair' : 'grab';
            }
        }
    });

    canvas.addEventListener('mouseleave', () => {
        if (transformState.mode === 'none') {
            canvas.style.cursor = 'default';
        }
    });
}

bindCanvasEvents(mainCanvas);

window.addEventListener('mousemove', (e) => {
    if (!transformState || transformState.mode === 'none' || !currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const targetCanvas = activeCanvas || mainCanvas;

    if (transformState.mode === 'pan') {
        const moveDx = e.clientX - transformState.startClientX;
        const moveDy = e.clientY - transformState.startClientY;
        if (!transformState.hasMoved && Math.hypot(moveDx, moveDy) > 3) {
            transformState.hasMoved = true;
            viewIsAutoFit = false;
        }
        if (transformState.hasMoved || !transformState.deselectOnClick) {
            targetCanvas.style.cursor = 'grabbing';
            viewX = transformState.startViewX + moveDx;
            viewY = transformState.startViewY + moveDy;
            drawCanvas(currentFileId);
        }
        return;
    }

    let { x, y } = getCanvasCoords(targetCanvas, e);
    const isCtrlPressed = e.ctrlKey || e.metaKey;

    if (transformState.mode === 'moving') {
        targetCanvas.style.cursor = 'move';
        const snapped = getEdgeSnap(x, y, isCtrlPressed);
        let dx = snapped.x - transformState.startX;
        let dy = snapped.y - transformState.startY;
        if (e.shiftKey) {
            if (Math.abs(dx) >= Math.abs(dy)) dy = 0;
            else dx = 0;
        }

        if (Math.hypot(dx, dy) > 0.5) {
            transformState.hasModified = true;
        }

        if (transformState.initialMultiRects) {
            Object.keys(transformState.initialMultiRects).forEach(idxStr => {
                const idx = parseInt(idxStr);
                const rect = fileData.rects[idx];
                const init = transformState.initialMultiRects[idx];
                if (rect && init) {
                    updateRectFromParams(rect, init.cx + dx, init.cy + dy, init.w, init.h, init.angle);
                }
            });
        } else {
            const init = transformState.initialHandles;
            const rect = fileData.rects[transformState.rectIndex];
            if (rect && init) {
                updateRectFromParams(rect, init.cx + dx, init.cy + dy, init.w, init.h, init.angle);
            }
        }
        drawCanvas(currentFileId);
    } else if (transformState.mode === 'resizing') {
        targetCanvas.style.cursor = getHandleCursor(transformState.initialHandles, transformState.handleIndex);
        const snapped = getEdgeSnap(x, y, isCtrlPressed);
        const curX = snapped.x;
        const curY = snapped.y;

        const dx = curX - transformState.startX;
        const dy = curY - transformState.startY;
        const init = transformState.initialHandles;
        const rect = fileData.rects[transformState.rectIndex];
        if (rect) {
            const hIdx = transformState.handleIndex;
            const proj_w = dx * init.u_w[0] + dy * init.u_w[1];
            const proj_h = dx * init.u_h[0] + dy * init.u_h[1];
            const isAltCenter = e.altKey;
            const scaleMul = isAltCenter ? 2 : 1;

            let new_w = init.w;
            let new_h = init.h;
            let delta_w = 0;
            let delta_h = 0;
            let new_cx = init.cx;
            let new_cy = init.cy;

            if (hIdx === 2) {
                new_w = Math.max(15, init.w + proj_w * scaleMul);
                new_h = Math.max(15, init.h + proj_h * scaleMul);
                if (e.shiftKey) new_h = Math.max(15, new_w * (init.h / init.w));
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    delta_h = new_h - init.h;
                    new_cx = init.cx + (delta_w * init.u_w[0] + delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy + (delta_w * init.u_w[1] + delta_h * init.u_h[1]) * 0.5;
                }
            } else if (hIdx === 0) {
                new_w = Math.max(15, init.w - proj_w * scaleMul);
                new_h = Math.max(15, init.h - proj_h * scaleMul);
                if (e.shiftKey) new_h = Math.max(15, new_w * (init.h / init.w));
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    delta_h = new_h - init.h;
                    new_cx = init.cx - (delta_w * init.u_w[0] + delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy - (delta_w * init.u_w[1] + delta_h * init.u_h[1]) * 0.5;
                }
            } else if (hIdx === 1) {
                new_w = Math.max(15, init.w - proj_w * scaleMul);
                new_h = Math.max(15, init.h + proj_h * scaleMul);
                if (e.shiftKey) new_h = Math.max(15, new_w * (init.h / init.w));
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    delta_h = new_h - init.h;
                    new_cx = init.cx + (-delta_w * init.u_w[0] + delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy + (-delta_w * init.u_w[1] + delta_h * init.u_h[1]) * 0.5;
                }
            } else if (hIdx === 3) {
                new_w = Math.max(15, init.w + proj_w * scaleMul);
                new_h = Math.max(15, init.h - proj_h * scaleMul);
                if (e.shiftKey) new_h = Math.max(15, new_w * (init.h / init.w));
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    delta_h = new_h - init.h;
                    new_cx = init.cx + (delta_w * init.u_w[0] - delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy + (delta_w * init.u_w[1] - delta_h * init.u_h[1]) * 0.5;
                }
            } else if (hIdx === 4) {
                new_w = Math.max(15, init.w - proj_w * scaleMul);
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    new_cx = init.cx - (delta_w * init.u_w[0]) * 0.5;
                    new_cy = init.cy - (delta_w * init.u_w[1]) * 0.5;
                }
            } else if (hIdx === 5) {
                new_h = Math.max(15, init.h + proj_h * scaleMul);
                if (!isAltCenter) {
                    delta_h = new_h - init.h;
                    new_cx = init.cx + (delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy + (delta_h * init.u_h[1]) * 0.5;
                }
            } else if (hIdx === 6) {
                new_w = Math.max(15, init.w + proj_w * scaleMul);
                if (!isAltCenter) {
                    delta_w = new_w - init.w;
                    new_cx = init.cx + (delta_w * init.u_w[0]) * 0.5;
                    new_cy = init.cy + (delta_w * init.u_w[1]) * 0.5;
                }
            } else if (hIdx === 7) {
                new_h = Math.max(15, init.h - proj_h * scaleMul);
                if (!isAltCenter) {
                    delta_h = new_h - init.h;
                    new_cx = init.cx - (delta_h * init.u_h[0]) * 0.5;
                    new_cy = init.cy - (delta_h * init.u_h[1]) * 0.5;
                }
            }

            updateRectFromParams(rect, new_cx, new_cy, new_w, new_h, init.angle);
            transformState.hasModified = true;
            drawCanvas(currentFileId);
        }
    } else if (transformState.mode === 'rotating') {
        const init = transformState.initialHandles;
        targetCanvas.style.cursor = getRotateCursor(init.cx, init.cy, x, y);
        const rect = fileData.rects[transformState.rectIndex];
        if (rect) {
            const dAng = (Math.atan2(y - init.cy, x - init.cx) - Math.atan2(transformState.startY - init.cy, transformState.startX - init.cx)) * 180 / Math.PI;
            let new_angle = (init.angle + dAng) % 360;
            if (e.shiftKey) new_angle = Math.round(new_angle / 15) * 15;
            updateRectFromParams(rect, init.cx, init.cy, init.w, init.h, new_angle);
            transformState.hasModified = true;
            drawCanvas(currentFileId);
        }
    } else if (transformState.mode === 'drawing_new' || transformState.mode === 'marquee_select') {
        targetCanvas.style.cursor = 'crosshair';
        transformState.currentX = x;
        transformState.currentY = y;
        drawCanvas(currentFileId);
    }
});

window.addEventListener('mouseup', (e) => {
    if (!transformState || transformState.mode === 'none' || !currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const targetCanvas = activeCanvas || mainCanvas;

    if (transformState.mode === 'pan') {
        if (transformState.deselectOnClick && !transformState.hasMoved) {
            deselectAllCrops();
        }
        targetCanvas.style.cursor = 'grab';
        transformState.mode = 'none';
        return;
    }

    if (transformState.mode === 'marquee_select') {
        const x0 = Math.min(transformState.startX, transformState.currentX);
        const y0 = Math.min(transformState.startY, transformState.currentY);
        const w0 = Math.abs(transformState.currentX - transformState.startX);
        const h0 = Math.abs(transformState.currentY - transformState.startY);

        if (w0 >= 10 && h0 >= 10) {
            if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();
            (fileData.rects || []).forEach((r, idx) => {
                const rx = r.x, ry = r.y, rw = r.w, rh = r.h;
                const intersects = !(rx + rw < x0 || rx > x0 + w0 || ry + rh < y0 || ry > y0 + h0);
                if (intersects) fileData.selectedCropIndices.add(idx);
            });
            if (fileData.selectedCropIndices.size > 0) {
                fileData.selectedCropIndex = Array.from(fileData.selectedCropIndices)[0];
            }
            updateFileUiAfterRectsChange();
            log(`[${fileData.name}] 矩形多选，当前选中 ${fileData.selectedCropIndices.size} 个框。`);
        } else {
            drawCanvas(currentFileId);
        }
    } else if (transformState.mode === 'drawing_new') {
        const { x, y } = getCanvasCoords(targetCanvas, e);
        const x0 = Math.min(transformState.startX, x);
        const y0 = Math.min(transformState.startY, y);
        const w0 = Math.abs(x - transformState.startX);
        const h0 = Math.abs(y - transformState.startY);

        if (w0 >= 15 && h0 >= 15) {
            if (transformState.pendingSnapshot) {
                pushUndoState(currentFileId, transformState.pendingSnapshot);
            }
            const isExclude = transformState.drawType === 'exclude';
            const newRect = {
                x: Math.round(x0),
                y: Math.round(y0),
                w: Math.round(w0),
                h: Math.round(h0),
                orient: 0,
                excluded: isExclude,
                rotated: {
                    cx: Math.round(x0 + w0 / 2),
                    cy: Math.round(y0 + h0 / 2),
                    w: Math.round(w0),
                    h: Math.round(h0),
                    angle: 0,
                    points: computeBoxPoints(x0 + w0 / 2, y0 + h0 / 2, w0, h0, 0)
                }
            };
            fileData.rects.push(newRect);
            fileData.selectedCropIndex = fileData.rects.length - 1;
            if (!fileData.selectedCropIndices) fileData.selectedCropIndices = new Set();
            fileData.selectedCropIndices.clear();
            fileData.selectedCropIndices.add(fileData.selectedCropIndex);

            updateFileUiAfterRectsChange();
            log(`[${fileData.name}] ${isExclude ? '新建排除区' : '新建框选'} #${fileData.rects.length} (${Math.round(w0)}×${Math.round(h0)})`);
        } else {
            drawCanvas(currentFileId);
        }
    } else if (transformState.mode === 'moving' || transformState.mode === 'resizing' || transformState.mode === 'rotating') {
        if (transformState.hasModified && transformState.pendingSnapshot) {
            pushUndoState(currentFileId, transformState.pendingSnapshot);
            scheduleAutoSaveState();
            renderCropPreviews(currentFileId);
        } else if (transformState.mode === 'moving' && transformState.pendingSingleSelectIdx >= 0) {
            // 多选状态下纯单击其中某个框（未拖动）：切换为单选该框
            selectCrop(transformState.pendingSingleSelectIdx, false);
        } else {
            updateCropSelectionVisuals(currentFileId);
        }
        updateInspectorActionStates();
    } else {
        updateCropSelectionVisuals(currentFileId);
        updateInspectorActionStates();
    }

    transformState.mode = 'none';
});

function navigateToSiblingFile(delta) {
    const sortedIds = getSortedFileIds();
    if (sortedIds.length <= 1) return;
    const curIdx = sortedIds.indexOf(currentFileId);
    let nextIdx = (curIdx === -1 ? 0 : curIdx) + delta;
    if (nextIdx < 0) nextIdx = 0;
    if (nextIdx >= sortedIds.length) nextIdx = sortedIds.length - 1;
    if (nextIdx !== curIdx) {
        selectFile(sortedIds[nextIdx], true);
    }
}

// 键盘微调（WSAD / 方向键 / QE）防抖撤销归组
let nudgeUndoTimer = null;
let nudgePendingFileId = null;
let nudgePendingSnapshot = null;

function flushPendingNudge() {
    if (nudgeUndoTimer) {
        clearTimeout(nudgeUndoTimer);
        nudgeUndoTimer = null;
    }
    if (nudgePendingFileId && nudgePendingSnapshot && filesMap[nudgePendingFileId]) {
        const fid = nudgePendingFileId;
        const snap = nudgePendingSnapshot;
        nudgePendingFileId = null;
        nudgePendingSnapshot = null;
        pushUndoState(fid, snap);
        if (fid === currentFileId) {
            renderCropPreviews(fid);
            updateInspectorActionStates();
        }
        scheduleAutoSaveState();
    } else {
        nudgePendingFileId = null;
        nudgePendingSnapshot = null;
    }
}

function nudgeSelectedCrops(dx, dy, dAngle = 0) {
    if (!currentFileId || !filesMap[currentFileId]) return;
    const fileData = filesMap[currentFileId];
    const selIndices = getSelectedCropIndices(fileData);
    if (selIndices.length === 0) return;

    if (nudgePendingFileId && nudgePendingFileId !== currentFileId) {
        flushPendingNudge();
    }
    if (!nudgePendingSnapshot) {
        nudgePendingFileId = currentFileId;
        nudgePendingSnapshot = createSnapshot(currentFileId);
    }

    selIndices.forEach(idx => {
        const rect = fileData.rects[idx];
        if (!rect) return;
        const hInfo = getTransformHandles(rect);
        updateRectFromParams(rect, hInfo.cx + dx, hInfo.cy + dy, hInfo.w, hInfo.h, hInfo.angle + dAngle);
    });

    drawCanvas(currentFileId);
    clearTimeout(nudgeUndoTimer);
    nudgeUndoTimer = setTimeout(flushPendingNudge, 450);
}

function cancelActiveTransform() {
    if (!transformState || transformState.mode === 'none' || !currentFileId || !filesMap[currentFileId]) return false;
    const mode = transformState.mode;
    if (mode === 'pan') {
        viewX = transformState.startViewX;
        viewY = transformState.startViewY;
        transformState.mode = 'none';
        drawCanvas(currentFileId);
        return true;
    }
    if (transformState.pendingSnapshot && (mode === 'moving' || mode === 'resizing' || mode === 'rotating')) {
        const fileData = filesMap[currentFileId];
        fileData.rects = JSON.parse(JSON.stringify(transformState.pendingSnapshot.rects || []));
    }
    transformState.mode = 'none';
    drawCanvas(currentFileId);
    updateCropSelectionVisuals(currentFileId);
    return true;
}

// 阻止浏览器默认 Ctrl+滚轮缩放整个页面，避免干扰画布缩放
window.addEventListener('wheel', (e) => {
    if (e.ctrlKey || e.metaKey) {
        e.preventDefault();
    }
}, { passive: false });

// 快捷键管理（贴合 Photoshop 常用习惯）
window.addEventListener('keydown', (e) => {
    const isCtrl = e.ctrlKey || e.metaKey;
    const key = e.key ? e.key.toLowerCase() : '';
    const code = e.code || '';

    // Ctrl+S 立即手动保存工作区状态（无论焦点在哪个元素上都全局拦截）
    if (isCtrl && (key === 's' || code === 'KeyS')) {
        e.preventDefault();
        flushPendingNudge();
        saveWorkspaceState(true);
        return;
    }

    // Escape：优先关弹窗 -> 取消进行中的拖拽 -> 取消选框选择
    if (e.key === 'Escape') {
        if (exportModal && exportModal.style.display !== 'none') {
            closeExportModal();
            return;
        }
        if (cancelActiveTransform()) {
            e.preventDefault();
            return;
        }
        if (currentFileId && filesMap[currentFileId]) {
            deselectAllCrops();
        }
        return;
    }

    const tag = (e.target && e.target.tagName) ? e.target.tagName.toLowerCase() : '';
    if (tag === 'input' || tag === 'textarea' || tag === 'select') return;
    if (exportModal && exportModal.style.display !== 'none') return;

    if (code === 'Space') {
        e.preventDefault();
        if (!isSpaceDown) {
            isSpaceDown = true;
            if (mainCanvas && transformState.mode === 'none') {
                mainCanvas.style.cursor = 'grab';
            }
        }
        return;
    }

    // Ctrl 组合快捷键
    if (isCtrl) {
        if (key === 'a' || code === 'KeyA') {
            e.preventDefault();
            selectAllCrops();
            return;
        }
        if (key === 'd' || code === 'KeyD') {
            e.preventDefault();
            deselectAllCrops();
            return;
        }
        if (key === 'j' || code === 'KeyJ') {
            e.preventDefault();
            duplicateSelectedCrops();
            return;
        }
        if (key === 'z' || code === 'KeyZ') {
            e.preventDefault();
            if (e.shiftKey) redo();
            else undo();
            return;
        }
        if (key === 'y' || code === 'KeyY') {
            e.preventDefault();
            redo();
            return;
        }
        if (key === '0' || code === 'Digit0' || code === 'Numpad0') {
            e.preventDefault();
            if (currentFileId && filesMap[currentFileId] && filesMap[currentFileId]._cachedImg) {
                resetCanvasView(filesMap[currentFileId]._cachedImg);
                drawCanvas(currentFileId);
            }
            return;
        }
        if (key === '1' || code === 'Digit1' || code === 'Numpad1') {
            e.preventDefault();
            setCanvasZoomCentered(1);
            return;
        }
        if (key === '=' || key === '+' || code === 'Equal' || code === 'NumpadAdd') {
            e.preventDefault();
            zoomCanvasBy(1.25);
            return;
        }
        if (key === '-' || code === 'Minus' || code === 'NumpadSubtract') {
            e.preventDefault();
            zoomCanvasBy(1 / 1.25);
            return;
        }
        return;
    }

    if (e.altKey) return;

    // WSAD / 方向键微调选中框位置（Shift 加速 10px）
    const moveStep = e.shiftKey ? 10 : 1;
    if (key === 'w' || code === 'KeyW' || e.key === 'ArrowUp') {
        e.preventDefault();
        nudgeSelectedCrops(0, -moveStep, 0);
        return;
    }
    if (key === 's' || code === 'KeyS' || e.key === 'ArrowDown') {
        e.preventDefault();
        nudgeSelectedCrops(0, moveStep, 0);
        return;
    }
    if (key === 'a' || code === 'KeyA' || e.key === 'ArrowLeft') {
        e.preventDefault();
        nudgeSelectedCrops(-moveStep, 0, 0);
        return;
    }
    if (key === 'd' || code === 'KeyD' || e.key === 'ArrowRight') {
        e.preventDefault();
        nudgeSelectedCrops(moveStep, 0, 0);
        return;
    }

    // Q / E 微调旋转选中框（默认 0.5°，Shift 加速 5°）
    const rotStep = e.shiftKey ? 5 : 0.5;
    if (key === 'q' || code === 'KeyQ') {
        e.preventDefault();
        nudgeSelectedCrops(0, 0, -rotStep);
        return;
    }
    if (key === 'e' || code === 'KeyE') {
        e.preventDefault();
        nudgeSelectedCrops(0, 0, rotStep);
        return;
    }

    // Tab / Shift+Tab 循环切换选框
    if (e.key === 'Tab' && currentFileId && filesMap[currentFileId]) {
        e.preventDefault();
        cycleSelectedCrop(e.shiftKey ? -1 : 1);
        return;
    }

    if (key === 'pageup' || key === '[') {
        e.preventDefault();
        navigateToSiblingFile(-1);
        return;
    }
    if (key === 'pagedown' || key === ']') {
        e.preventDefault();
        navigateToSiblingFile(1);
        return;
    }
    if (key === 'r' || code === 'KeyR') {
        e.preventDefault();
        if (e.shiftKey) {
            resetSelectedCropsToObb();
        } else if (currentFileId && filesMap[currentFileId] && filesMap[currentFileId]._cachedImg) {
            resetCanvasView(filesMap[currentFileId]._cachedImg);
            drawCanvas(currentFileId);
        }
    } else if (key === 'm' || code === 'KeyM') {
        e.preventDefault();
        mergeSelectedCrops();
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
        e.preventDefault();
        flushPendingNudge();
        deleteSelectedCrop();
    }
});

window.addEventListener('keyup', (e) => {
    if (e.code === 'Space') {
        isSpaceDown = false;
        if (mainCanvas && transformState.mode === 'none') {
            mainCanvas.style.cursor = 'default';
        }
    }
});

function drawCanvas(targetFileId) {
    const fileId = targetFileId || currentFileId;
    if (!fileId || !filesMap[fileId] || fileId !== currentFileId) return;
    const fileData = filesMap[fileId];

    const canvas = mainCanvas;
    if (!canvas) return;
    const canvasCtx = canvas.getContext('2d');
    const isAutoRotate = !!fileData.params.auto_rotate;

    const fileMode = fileData.debugMode || 'original';
    const imageSrc = fileMode === 'original' ? fileData.thumbnail : fileData.debugImgSrc;
    if (!imageSrc) {
        if (fileMode !== 'original') {
            requestPreview(fileId);
        }
        return;
    }

    const render = (img) => {
        const boxRect = fitMainCanvasSize();
        if (!boxRect) return;

        if (viewInitializedForFileId !== fileId || viewIsAutoFit) {
            resetCanvasView(img);
            viewInitializedForFileId = fileId;
        }
        updateZoomLabel();

        canvasCtx.clearRect(0, 0, boxRect.width, boxRect.height);
        canvasCtx.save();
        canvasCtx.translate(viewX, viewY);
        canvasCtx.scale(viewScale, viewScale);

        canvasCtx.imageSmoothingEnabled = true;
        canvasCtx.imageSmoothingQuality = 'high';
        canvasCtx.drawImage(img, 0, 0);

        if (fileMode === 'original') {
            const strokeColor = 'rgba(2, 132, 199, 0.78)';
            const selectedColor = '#007aff';
            const dangerColor = '#dc2626';
            const rects = fileData.rects || [];

            const s = viewScale || 1;
            const calculatedLineWidth = 1.6 / s;
            const fontSize = 12 / s;
            const paddingOffset = 3 / s;
            const handlePx = 9 / s;

            const selIndices = fileData.selectedCropIndices || new Set();

            rects.forEach((rect, index) => {
                const isSelected = (fileId === currentFileId) && selIndices.has(index);
                const isExcluded = !!rect.excluded;

                let currentStroke = strokeColor;
                if (isExcluded) {
                    currentStroke = isSelected ? dangerColor : 'rgba(220, 38, 38, 0.85)';
                } else if (isSelected) {
                    currentStroke = selectedColor;
                }

                canvasCtx.strokeStyle = currentStroke;
                canvasCtx.lineWidth = calculatedLineWidth + (isSelected ? 0.9 / s : 0);

                const hInfo = getTransformHandles(rect);
                const pts = hInfo.corners;

                const labelPrefix = isExcluded ? '[排 ' : '[';
                const label = `${labelPrefix}#${index + 1}]`;

                let anchorX, anchorY;
                if (isAutoRotate && pts) {
                    canvasCtx.beginPath();
                    canvasCtx.moveTo(pts[0][0], pts[0][1]);
                    canvasCtx.lineTo(pts[1][0], pts[1][1]);
                    canvasCtx.lineTo(pts[2][0], pts[2][1]);
                    canvasCtx.lineTo(pts[3][0], pts[3][1]);
                    canvasCtx.closePath();
                    if (isExcluded) {
                        canvasCtx.fillStyle = isSelected ? 'rgba(220, 38, 38, 0.22)' : 'rgba(220, 38, 38, 0.14)';
                        canvasCtx.fill();
                    } else if (isSelected) {
                        canvasCtx.fillStyle = 'rgba(0, 122, 255, 0.14)';
                        canvasCtx.fill();
                    }
                    canvasCtx.stroke();

                    // 取距离画面左上方向最近的实际顶点，避免外接框悬空导致标签飘入相邻照片
                    let tl = pts[0];
                    for (let i = 1; i < pts.length; i++) {
                        if (pts[i][0] + pts[i][1] < tl[0] + tl[1]) {
                            tl = pts[i];
                        }
                    }
                    anchorX = tl[0];
                    anchorY = tl[1];
                } else {
                    if (isExcluded) {
                        canvasCtx.fillStyle = isSelected ? 'rgba(220, 38, 38, 0.22)' : 'rgba(220, 38, 38, 0.14)';
                        canvasCtx.fillRect(rect.x, rect.y, rect.w, rect.h);
                    } else if (isSelected) {
                        canvasCtx.fillStyle = 'rgba(0, 122, 255, 0.14)';
                        canvasCtx.fillRect(rect.x, rect.y, rect.w, rect.h);
                    }
                    canvasCtx.strokeRect(rect.x, rect.y, rect.w, rect.h);

                    anchorX = rect.x;
                    anchorY = rect.y;
                }

                // 将编号标签紧贴绘制在选框内部左上角，避开选中态角手柄且不压到相邻照片
                canvasCtx.fillStyle = currentStroke;
                canvasCtx.font = `bold ${fontSize}px "JetBrains Mono", Consolas, monospace`;
                const textWidth = canvasCtx.measureText(label).width;

                const rectH = fontSize + (paddingOffset * 2);
                const rectW = textWidth + (paddingOffset * 2);
                const innerInset = 8 / s;
                const boxW = isAutoRotate ? hInfo.w : rect.w;
                const boxH = isAutoRotate ? hInfo.h : rect.h;
                let labelX, labelY;
                if (boxW < rectW + innerInset * 2 || boxH < rectH + innerInset * 2) {
                    labelX = hInfo.cx - rectW / 2;
                    labelY = hInfo.cy - rectH / 2;
                } else {
                    labelX = anchorX + innerInset;
                    labelY = anchorY + innerInset;
                }

                canvasCtx.fillRect(labelX, labelY, rectW, rectH);
                canvasCtx.fillStyle = '#ffffff';
                canvasCtx.fillText(label, labelX + paddingOffset, labelY + fontSize);

                // 所有选中框统一显示控制手柄与中心锚点，单选与多选视觉特效一致
                if (isSelected && fileId === currentFileId) {
                    canvasCtx.fillStyle = '#ffffff';
                    canvasCtx.strokeStyle = isExcluded ? dangerColor : '#0055b3';
                    canvasCtx.lineWidth = 1.6 / s;

                    hInfo.handles.forEach(hp => {
                        canvasCtx.fillRect(hp[0] - handlePx / 2, hp[1] - handlePx / 2, handlePx, handlePx);
                        canvasCtx.strokeRect(hp[0] - handlePx / 2, hp[1] - handlePx / 2, handlePx, handlePx);
                    });

                    canvasCtx.beginPath();
                    canvasCtx.arc(hInfo.cx, hInfo.cy, handlePx / 2.5, 0, Math.PI * 2);
                    canvasCtx.fillStyle = isExcluded ? dangerColor : selectedColor;
                    canvasCtx.fill();
                    canvasCtx.stroke();
                }
            });

            if (fileId === currentFileId && transformState && transformState.mode === 'marquee_select') {
                const x0 = Math.min(transformState.startX, transformState.currentX);
                const y0 = Math.min(transformState.startY, transformState.currentY);
                const w0 = Math.abs(transformState.currentX - transformState.startX);
                const h0 = Math.abs(transformState.currentY - transformState.startY);

                canvasCtx.save();
                canvasCtx.strokeStyle = '#0284c7';
                canvasCtx.lineWidth = 1.5 / s;
                canvasCtx.setLineDash([4 / s, 4 / s]);
                canvasCtx.strokeRect(x0, y0, w0, h0);
                canvasCtx.fillStyle = 'rgba(2, 132, 199, 0.12)';
                canvasCtx.fillRect(x0, y0, w0, h0);
                canvasCtx.restore();
            } else if (fileId === currentFileId && transformState && transformState.mode === 'drawing_new') {
                const x0 = Math.min(transformState.startX, transformState.currentX);
                const y0 = Math.min(transformState.startY, transformState.currentY);
                const w0 = Math.abs(transformState.currentX - transformState.startX);
                const h0 = Math.abs(transformState.currentY - transformState.startY);

                const isExcludeDraw = transformState.drawType === 'exclude';
                canvasCtx.save();
                canvasCtx.strokeStyle = isExcludeDraw ? dangerColor : selectedColor;
                canvasCtx.lineWidth = calculatedLineWidth;
                canvasCtx.setLineDash([6 / s, 4 / s]);
                canvasCtx.strokeRect(x0, y0, w0, h0);
                canvasCtx.fillStyle = isExcludeDraw ? 'rgba(220, 38, 38, 0.18)' : 'rgba(37, 99, 235, 0.15)';
                canvasCtx.fillRect(x0, y0, w0, h0);
                canvasCtx.restore();
            }
        }
        canvasCtx.restore();
    };

    if (fileData._cachedImg && fileData._cachedImgSrc === imageSrc && fileData._cachedImg.complete) {
        render(fileData._cachedImg);
    } else {
        const img = new Image();
        img.onload = () => {
            fileData._cachedImg = img;
            fileData._cachedImgSrc = imageSrc;
            render(img);
        };
        img.src = imageSrc;
    }
}

const exportDestHint = document.getElementById('exportDestHint');

if (exportPathModeGroup) {
    exportPathModeGroup.querySelectorAll('.seg-btn').forEach(btn => {
        btn.addEventListener('click', () => {
            if (btn.disabled) return;
            setSegmentedValue(exportPathModeGroup, exportPathModeSelect, btn.dataset.value);
            updateExportPathUi();
            savePathPreferences();
        });
    });
}
if (exportFormatGroup) {
    exportFormatGroup.querySelectorAll('.seg-btn').forEach(btn => {
        btn.addEventListener('click', () => {
            if (btn.disabled) return;
            setSegmentedValue(exportFormatGroup, exportFormatSelect, btn.dataset.value);
            savePathPreferences();
        });
    });
}
if (customPathInput) {
    customPathInput.addEventListener('input', () => {
        updateExportPathUi();
    });
}
if (browseCustomPathBtn) {
    browseCustomPathBtn.addEventListener('click', async () => {
        try {
            const res = await fetch('/api/pick_folder', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ title: '选择切片保存的目标文件夹' })
            });
            if (!res.ok) return;
            const data = await res.json();
            if (data.folder && customPathInput) {
                customPathInput.value = data.folder;
                lastExportDirectory = data.folder;
                updateOpenExportDirBtn();
                updateExportPathUi();
            }
        } catch (_) {}
    });
}

function openExportModal() {
    if (openExportModalBtn && openExportModalBtn.disabled) return;
    if (!exportModal) return;

    if (customPathInput && !customPathInput.value.trim() && lastExportDirectory) {
        customPathInput.value = lastExportDirectory;
    }
    updateExportPathUi();
    updateBatchSummary();
    exportModal.style.display = 'flex';
}

function closeExportModal() {
    if (!exportModal) return;
    exportModal.style.display = 'none';
}

if (openExportModalBtn) openExportModalBtn.addEventListener('click', openExportModal);
if (closeExportModalBtn) closeExportModalBtn.addEventListener('click', closeExportModal);
if (cancelExportModalBtn) cancelExportModalBtn.addEventListener('click', closeExportModal);
if (exportModal) {
    exportModal.addEventListener('click', (e) => {
        if (e.target === exportModal) closeExportModal();
    });
}

exportBtn.addEventListener('click', async () => {
    if (!sessionId || Object.keys(filesMap).length === 0) return;

    const exportMode = (exportPathModeSelect && exportPathModeSelect.value === 'zip') ? 'zip' : 'custom';
    const customPath = (customPathInput && customPathInput.value.trim()) ? customPathInput.value.trim() : '';

    if (exportMode === 'custom' && !customPath) {
        showToast('请选择切片保存的本地文件夹');
        if (browseCustomPathBtn) {
            browseCustomPathBtn.click();
        } else if (customPathInput) {
            customPathInput.focus();
        }
        return;
    }

    const exportFormat = (exportFormatSelect ? exportFormatSelect.value : 'jpg').toLowerCase();
    const namingTemplate = (namingTemplateInput && namingTemplateInput.value.trim())
        ? namingTemplateInput.value.trim()
        : '{original}_{index:02d}';
    const flat = !!(flatExportCheck && flatExportCheck.checked);

    const filesPayload = Object.keys(filesMap).map(fileId => ({
        file_id: fileId,
        filename: filesMap[fileId].name,
        source_dir: filesMap[fileId].source_dir || '',
        source_path: filesMap[fileId].source_path || '',
        rects: (filesMap[fileId].rects || []).filter(r => !r.excluded),
        bg_type: filesMap[fileId].params.bg_type,
        auto_rotate: filesMap[fileId].params.auto_rotate,
        padding: filesMap[fileId].params.padding
    }));
    const totalFiles = filesPayload.length;
    const totalRects = filesPayload.reduce((n, f) => n + f.rects.length, 0);

    const targetDesc = (exportMode === 'zip') ? 'ZIP 压缩包' : `本机路径 [${customPath}]`;

    log(`开始批量裁剪。格式: ${exportFormat.toUpperCase()}，模板: ${namingTemplate}，总文件: ${totalFiles}，切片约 ${totalRects} 张，目标: ${targetDesc}${flat ? ' (平铺)' : ''}`);
    setExportBusy(true, '正在导出…');

    try {
        if (exportMode === 'zip') {
            const zipEntries = [];
            let croppedCount = 0;

            for (let i = 0; i < filesPayload.length; i++) {
                const fileItem = filesPayload[i];
                setExportBusy(true, `导出中 ${i + 1}/${totalFiles}`);
                if (!fileItem.rects.length) {
                    log(`[${i + 1}/${totalFiles}] ${fileItem.filename}: 无有效裁剪框，跳过。`);
                    continue;
                }
                log(`正在裁剪 [${i + 1}/${totalFiles}]: ${fileItem.filename}（${fileItem.rects.length} 张切片）…`);

                const res = await fetch('/api/export', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({
                        session_id: sessionId,
                        export_type: 'images',
                        format: exportFormat,
                        naming_template: namingTemplate,
                        quality: 100,
                        flat,
                        collect_sample: !!(collectObbSampleCheck && collectObbSampleCheck.checked),
                        files: [fileItem]
                    })
                });

                if (!res.ok) {
                    throw new Error(await readApiError(res, `裁剪失败: ${fileItem.filename}`));
                }

                const data = await res.json();
                if (data.error) throw new Error(data.error);

                const images = data.images || [];
                for (const img of images) {
                    const entryName = img.path || (flat ? (img.name.startsWith(img.folder) ? img.name : `${img.folder}_${img.name}`) : `${img.folder}/${img.name}`);
                    zipEntries.push({
                        name: entryName,
                        data: base64ToUint8Array(img.data)
                    });
                }
                croppedCount += images.length;
                log(`[${fileItem.filename}] 已提取 ${images.length} 张，累计 ${croppedCount} 张。`);
            }

            if (zipEntries.length === 0) {
                throw new Error('没有提取到任何裁剪后的图片，请调整裁剪参数。');
            }

            setExportBusy(true, '正在打包…');
            log(`正在打包 ${zipEntries.length} 张图片为 ZIP 压缩包…`);
            const zipBlob = buildStoreZip(zipEntries);
            const zipName = `batch_cropped_${exportFormat}_${Date.now().toString(36)}.zip`;
            downloadBlobNative(zipBlob, zipName);
            showToast(`已成功打包下载 ${zipEntries.length} 张切片 (ZIP)`);
            log(`导出完成！已通过浏览器下载: ${zipName}（共 ${zipEntries.length} 张，${exportFormat.toUpperCase()} 格式）。`);
            closeExportModal();
        } else {
            let savedCount = 0;
            let lastPath = '';

            for (let i = 0; i < filesPayload.length; i++) {
                const fileItem = filesPayload[i];
                setExportBusy(true, `保存中 ${i + 1}/${totalFiles}`);
                if (!fileItem.rects.length) {
                    log(`[${i + 1}/${totalFiles}] ${fileItem.filename}: 无有效裁剪框，跳过。`);
                    continue;
                }
                log(`正在写入目标路径 [${i + 1}/${totalFiles}]: ${fileItem.filename}…`);

                const res = await fetch('/api/export', {
                    method: 'POST',
                    headers: { 'Content-Type': 'application/json' },
                    body: JSON.stringify({
                        session_id: sessionId,
                        export_type: 'local',
                        path_mode: 'custom',
                        custom_path: customPath,
                        format: exportFormat,
                        naming_template: namingTemplate,
                        quality: 100,
                        flat,
                        collect_sample: !!(collectObbSampleCheck && collectObbSampleCheck.checked),
                        files: [fileItem]
                    })
                });

                if (!res.ok) {
                    throw new Error(await readApiError(res, `写入失败: ${fileItem.filename}`));
                }

                const data = await res.json();
                if (data.error) throw new Error(data.error);

                savedCount += data.count || 0;
                lastPath = data.local_path || lastPath;
                log(`[${fileItem.filename}] ${data.message || '已写入'}`);
            }

            if (lastPath) {
                lastExportDirectory = lastPath;
                localStorage.setItem('autocropper_last_export_dir', lastPath);
                updateOpenExportDirBtn();
            }

            const targetMsg = lastPath ? `至 ${lastPath}` : '';
            showToast(`切片已全部导出成功！共写入 ${savedCount} 张${targetMsg ? ' ' + targetMsg : ''}`, 5000, '打开文件夹 ↗', () => {
                openExportFolder(lastExportDirectory);
            });
            log(`批量裁剪保存成功！共写入约 ${savedCount} 张 ${exportFormat.toUpperCase()} 照片。`);
            if (lastPath) log(`输出物理目录: ${lastPath}`);
            closeExportModal();
        }
    } catch (err) {
        showToast(`导出出错: ${err.message || err}`, 3000);
        log(`导出出错: ${err.message || err}`);
    } finally {
        setExportBusy(false);
    }
});

if (customPathInput) customPathInput.addEventListener('input', savePathPreferences);
if (exportFormatSelect) exportFormatSelect.addEventListener('change', savePathPreferences);
if (namingTemplateInput) namingTemplateInput.addEventListener('input', savePathPreferences);
if (flatExportCheck) flatExportCheck.addEventListener('change', savePathPreferences);


// 窗口及画布容器尺寸变动时重新触发画布自适应刷新
window.addEventListener('resize', () => {
    if (currentFileId && filesMap[currentFileId]) {
        drawCanvas(currentFileId);
    }
});

if (typeof ResizeObserver !== 'undefined' && canvasBox) {
    const canvasResizeObserver = new ResizeObserver(() => {
        if (currentFileId && filesMap[currentFileId]) {
            drawCanvas(currentFileId);
        }
    });
    canvasResizeObserver.observe(canvasBox);
}

// 页面加载完成后恢复上次工作状态
if (document.readyState === 'complete' || document.readyState === 'interactive') {
    restoreWorkspaceState();
} else {
    window.addEventListener('DOMContentLoaded', () => {
        restoreWorkspaceState();
    });
}

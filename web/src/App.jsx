import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  CheckCircle2,
  FolderOpen,
  Play,
  Square,
  Search,
  Trash2,
  Save,
  ShieldCheck,
  Eye,
  EyeOff,
  ExternalLink,
  Database,
  AlertTriangle,
  FileText,
  ArrowRightLeft,
} from 'lucide-react';

const POLL_INTERVAL_MS = 350;

async function apiGet(path) {
  const res = await fetch(path);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

async function apiPost(path, body = {}) {
  const res = await fetch(path, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  return res.json();
}

export default function App() {
  const [state, setState] = useState(null);
  const [maxFiles, setMaxFiles] = useState('10');
  const [categoryFilter, setCategoryFilter] = useState('All');
  const [conditionInput, setConditionInput] = useState('');
  const [allowedTypes, setAllowedTypes] = useState({
    pdf: true,
    docx: true,
    doc: true,
    xlsx: true,
    xls: true,
  });
  const [showConstraints, setShowConstraints] = useState(true);
  const [viewMode, setViewMode] = useState('split');
  const [docTypeFilter, setDocTypeFilter] = useState('all');
  const [searchQuery, setSearchQuery] = useState('');
  const [banner, setBanner] = useState(null);
  const [initialized, setInitialized] = useState(false);
  const [deleteFilesOnDisk, setDeleteFilesOnDisk] = useState(false);
  const [confirmAction, setConfirmAction] = useState(null);

  const logEndRef = useRef(null);

  const fetchState = async () => {
    try {
      const data = await apiGet('/api/state');
      setState(data);
      if (!initialized) {
        setMaxFiles(String(data.max_files || 10));
        setCategoryFilter(data.category_filter || 'All');
        setConditionInput(data.saved_condition || '');
        if (data.allowed_types) setAllowedTypes(data.allowed_types);
        setInitialized(true);
      }
      if (data.status_banner) {
        setBanner(data.status_banner);
      }
    } catch {
      // Backend might be restarting
    }
  };

  useEffect(() => {
    fetchState();
    const timer = setInterval(fetchState, POLL_INTERVAL_MS);
    return () => clearInterval(timer);
  }, [initialized]);

  useEffect(() => {
    if (logEndRef.current) {
      logEndRef.current.scrollIntoView({ behavior: 'auto' });
    }
  }, [state?.logs?.length]);

  const isRunning = Boolean(state?.is_running);

  const handlePickFolder = async () => {
    const res = await apiPost('/api/pick-folder');
    if (res.output_dir) {
      fetchState();
    }
  };

  const handleOpenFolder = async () => {
    await apiPost('/api/open-folder');
  };

  const handleOpenFile = async (filePath) => {
    await apiPost('/api/open-file', { file_path: filePath });
  };

  const updateTypes = async (nextTypes) => {
    setAllowedTypes(nextTypes);
    await apiPost('/api/settings/types', nextTypes);
    fetchState();
  };

  const handleSaveCondition = async (value) => {
    const trimmed = value.trim();
    setConditionInput(trimmed);
    await apiPost('/api/settings/condition', { condition: trimmed });
    fetchState();
  };

  const handleStart = async () => {
    setBanner(null);
    const res = await apiPost('/api/crawl/start', {
      max_files: Number(maxFiles) || 0,
      category_filter: categoryFilter,
      allowed_types: allowedTypes,
      condition: conditionInput.trim(),
    });
    if (res.error) {
      setBanner({ message: res.error, is_error: true });
    }
    fetchState();
  };

  const handleStop = async () => {
    await apiPost('/api/crawl/stop');
    fetchState();
  };

  const handleClearLogs = async () => {
    await apiPost('/api/logs/clear');
    fetchState();
  };

  const handleDeleteDoc = async (id) => {
    const res = await apiPost('/api/db/delete-doc', {
      id,
      delete_file: deleteFilesOnDisk,
    });
    if (res.error) setBanner({ message: res.error, is_error: true });
    fetchState();
  };

  const handleDbBulkAction = async (action) => {
    let res = {};
    if (action === 'clear-docs') {
      res = await apiPost('/api/db/clear-docs', { delete_files: deleteFilesOnDisk });
    } else if (action === 'clear-logs') {
      res = await apiPost('/api/db/clear-logs');
    } else if (action === 'reset-all') {
      res = await apiPost('/api/db/reset-all', { delete_files: deleteFilesOnDisk });
      if (!res.error) {
        setConditionInput('');
        setMaxFiles('10');
        setCategoryFilter('All');
        setAllowedTypes({ pdf: true, docx: true, doc: true, xlsx: true, xls: true });
      }
    }
    setConfirmAction(null);
    if (res.error) setBanner({ message: res.error, is_error: true });
    fetchState();
  };

  const handleConvertPickFolder = async () => {
    const res = await apiPost('/api/convert/pick-folder');
    if (res.source_dir) {
      fetchState();
    }
  };

  const handleConvertRun = async () => {
    setBanner(null);
    const res = await apiPost('/api/convert/run');
    if (res.error) {
      setBanner({ message: res.error, is_error: true });
    }
    fetchState();
  };

  const handleOpenConvertMaster = async () => {
    await apiPost('/api/convert/open-master');
  };

  const anyTypeSelected =
    allowedTypes.pdf || allowedTypes.docx || allowedTypes.doc || allowedTypes.xlsx || allowedTypes.xls;

  const selectedTypeLabels = useMemo(() => {
    const list = [];
    if (allowedTypes.pdf) list.push('PDF');
    if (allowedTypes.docx) list.push('DOCX');
    if (allowedTypes.doc) list.push('DOC');
    if (allowedTypes.xlsx) list.push('XLSX');
    if (allowedTypes.xls) list.push('XLS');
    return list;
  }, [allowedTypes]);

  const filteredDocs = useMemo(() => {
    const docs = state?.recent_docs || [];
    const q = searchQuery.trim().toLowerCase();
    return docs.filter((doc) => {
      const ext = (doc.file_ext || '').toLowerCase();
      if (docTypeFilter === 'pdf' && ext !== 'pdf') return false;
      if (docTypeFilter === 'word' && ext !== 'doc' && ext !== 'docx') return false;
      if (docTypeFilter === 'excel' && ext !== 'xls' && ext !== 'xlsx') return false;
      if (!q) return true;
      const hay = `${doc.ministry} ${doc.category} ${doc.decree_number} ${doc.file_name}`.toLowerCase();
      return hay.includes(q);
    });
  }, [state?.recent_docs, docTypeFilter, searchQuery]);

  const targetNum = Math.max(1, Number(maxFiles) || 1);
  const downloaded = state?.stats?.downloaded || 0;
  const progressPct = Math.min(100, Math.round((downloaded / targetNum) * 100));

  const wordAll = allowedTypes.doc && allowedTypes.docx;
  const excelAll = allowedTypes.xls && allowedTypes.xlsx;

  return (
    <div className="app-shell">
      {/* Header */}
      <header className="top-bar">
        <div className="brand">
          <h1>GovForm Crawler VN</h1>
          <span>Thu thập Biểu mẫu Điền Chính phủ (.gov.vn / vbpl.vn)</span>
        </div>

        <div className="top-actions">
          {state?.output_dir && (
            <button className="btn btn-sm" onClick={handleOpenFolder}>
              <FolderOpen size={14} />
              Mở thư mục
            </button>
          )}
          <button
            className={`btn btn-sm ${showConstraints ? 'btn-primary-soft' : ''}`}
            onClick={() => setShowConstraints((v) => !v)}
          >
            {showConstraints ? <EyeOff size={14} /> : <Eye size={14} />}
            {showConstraints ? 'Ẩn ràng buộc' : 'Hiện ràng buộc'}
          </button>
          <span className="pill pill-neutral">CSDL: {state?.total_in_db ?? 0} tệp</span>
          <span className={`pill ${isRunning ? 'pill-green' : 'pill-blue'}`}>
            ● {isRunning ? 'Đang cào dữ liệu' : 'Sẵn sàng'}
          </span>
        </div>
      </header>

      {/* Main Layout */}
      <div className="main-body">
        {/* Sidebar */}
        <aside className="sidebar">
          {/* Step 1: Folder */}
          <div className="card">
            <div className="card-header">
              <div className="card-title-group">
                <span className="step-badge">1</span>
                <span className="card-title">Thư mục lưu tệp</span>
              </div>
              <button className="btn btn-sm" disabled={isRunning} onClick={handlePickFolder}>
                {state?.output_dir ? 'Đổi' : 'Chọn...'}
              </button>
            </div>
            <div className={`path-box mono ${state?.output_dir ? '' : 'empty'}`}>
              {state?.output_dir || 'Chưa chọn (sẽ hỏi khi bấm Bắt đầu)'}
            </div>
          </div>

          {/* Step 2: File Types */}
          <div className="card">
            <div className="card-header">
              <div className="card-title-group">
                <span className="step-badge">2</span>
                <span className="card-title">Định dạng tài liệu</span>
              </div>
              <div style={{ display: 'flex', gap: 4 }}>
                <button
                  className="btn btn-sm"
                  disabled={isRunning}
                  onClick={() =>
                    updateTypes({ pdf: true, docx: true, doc: true, xlsx: true, xls: true })
                  }
                >
                  Tất cả
                </button>
                <button
                  className="btn btn-sm"
                  disabled={isRunning}
                  onClick={() =>
                    updateTypes({ pdf: false, docx: false, doc: false, xlsx: false, xls: false })
                  }
                >
                  Bỏ chọn
                </button>
              </div>
            </div>

            <div className="format-list">
              <div className="format-row">
                <label className="format-check">
                  <input
                    type="checkbox"
                    disabled={isRunning}
                    checked={allowedTypes.pdf}
                    onChange={(e) => updateTypes({ ...allowedTypes, pdf: e.target.checked })}
                  />
                  PDF
                </label>
                <div className="format-chips">
                  <button
                    className={`chip ${allowedTypes.pdf ? 'active-rose' : ''}`}
                    disabled={isRunning}
                    onClick={() => updateTypes({ ...allowedTypes, pdf: !allowedTypes.pdf })}
                  >
                    .pdf
                  </button>
                </div>
              </div>

              <div className="format-row">
                <label className="format-check">
                  <input
                    type="checkbox"
                    disabled={isRunning}
                    checked={wordAll}
                    onChange={(e) =>
                      updateTypes({
                        ...allowedTypes,
                        doc: e.target.checked,
                        docx: e.target.checked,
                      })
                    }
                  />
                  Word
                </label>
                <div className="format-chips">
                  <button
                    className={`chip ${allowedTypes.doc ? 'active-blue' : ''}`}
                    disabled={isRunning}
                    onClick={() => updateTypes({ ...allowedTypes, doc: !allowedTypes.doc })}
                  >
                    .doc
                  </button>
                  <button
                    className={`chip ${allowedTypes.docx ? 'active-blue' : ''}`}
                    disabled={isRunning}
                    onClick={() => updateTypes({ ...allowedTypes, docx: !allowedTypes.docx })}
                  >
                    .docx
                  </button>
                </div>
              </div>

              <div className="format-row">
                <label className="format-check">
                  <input
                    type="checkbox"
                    disabled={isRunning}
                    checked={excelAll}
                    onChange={(e) =>
                      updateTypes({
                        ...allowedTypes,
                        xls: e.target.checked,
                        xlsx: e.target.checked,
                      })
                    }
                  />
                  Excel
                </label>
                <div className="format-chips">
                  <button
                    className={`chip ${allowedTypes.xls ? 'active-green' : ''}`}
                    disabled={isRunning}
                    onClick={() => updateTypes({ ...allowedTypes, xls: !allowedTypes.xls })}
                  >
                    .xls
                  </button>
                  <button
                    className={`chip ${allowedTypes.xlsx ? 'active-green' : ''}`}
                    disabled={isRunning}
                    onClick={() => updateTypes({ ...allowedTypes, xlsx: !allowedTypes.xlsx })}
                  >
                    .xlsx
                  </button>
                </div>
              </div>
            </div>

            {!anyTypeSelected && (
              <div style={{ color: 'var(--amber)', fontSize: 11.5, marginTop: 6 }}>
                ⚠ Vui lòng chọn ít nhất 1 định dạng
              </div>
            )}
          </div>

          {/* Step 3: Condition */}
          <div className="card">
            <div className="card-header">
              <div className="card-title-group">
                <span className="step-badge">3</span>
                <span className="card-title">Điều kiện lọc</span>
              </div>
              <div style={{ display: 'flex', gap: 4 }}>
                {conditionInput && (
                  <button
                    className="btn btn-sm"
                    disabled={isRunning}
                    onClick={() => handleSaveCondition('')}
                  >
                    Xóa
                  </button>
                )}
                <button
                  className="btn btn-sm"
                  disabled={isRunning}
                  onClick={() => handleSaveCondition(conditionInput)}
                >
                  <Save size={12} />
                  Lưu
                </button>
              </div>
            </div>

            <input
              className="input"
              type="text"
              disabled={isRunning}
              placeholder="VD: tờ khai thuế, đơn xin, bảo hiểm..."
              value={conditionInput}
              onChange={(e) => setConditionInput(e.target.value)}
            />

            <div className="prev-condition-box">
              <div className="prev-condition-label">Điều kiện đã yêu cầu trước đó:</div>
              <div
                className={`prev-condition-value ${
                  state?.saved_condition ? '' : 'empty'
                }`}
              >
                {state?.saved_condition || 'Không có (cào mọi form điền)'}
              </div>
            </div>
          </div>

          {/* Step 4: Source & Count */}
          <div className="card">
            <div className="card-header">
              <div className="card-title-group">
                <span className="step-badge">4</span>
                <span className="card-title">Nguồn & Số lượng</span>
              </div>
            </div>

            <select
              className="input"
              disabled={isRunning}
              value={categoryFilter}
              onChange={(e) => setCategoryFilter(e.target.value)}
            >
              {(state?.categories || []).map((c) => (
                <option key={c.id} value={c.id}>
                  {c.label}
                </option>
              ))}
            </select>

            <div className="count-row">
              <span style={{ fontSize: 12.5, color: 'var(--text-secondary)' }}>
                Số tệp cần cào đủ:
              </span>
              <input
                className="input count-input"
                type="number"
                min={1}
                max={1000}
                disabled={isRunning}
                value={maxFiles}
                onChange={(e) => setMaxFiles(e.target.value)}
              />
            </div>

            <div className="preset-row">
              {['5', '10', '25', '50', '100'].map((p) => (
                <button
                  key={p}
                  className={`chip ${String(maxFiles) === p ? 'active-blue' : ''}`}
                  disabled={isRunning}
                  onClick={() => setMaxFiles(p)}
                >
                  {p}
                </button>
              ))}
            </div>
          </div>

          {/* Start / Stop */}
          {isRunning ? (
            <button className="btn btn-stop" onClick={handleStop}>
              <Square size={15} fill="currentColor" />
              Dừng cào
            </button>
          ) : (
            <button className="btn btn-start" onClick={handleStart}>
              <Play size={15} fill="currentColor" />
              Bắt đầu cào biểu mẫu
            </button>
          )}

          {banner && (
            <div className={`banner ${banner.is_error ? 'error' : 'success'}`}>
              {banner.message}
            </div>
          )}
        </aside>

        {/* Main Workspace */}
        <main className="workspace">
          {/* Status & Progress */}
          <div className="card stats-card">
            <div className="stats-row">
              <div className="stats-items">
                <div className="stat-item">
                  <span className="stat-label">Đã tải:</span>
                  <span className="stat-val" style={{ color: 'var(--green)' }}>
                    {downloaded}/{targetNum}
                  </span>
                </div>
                <div className="stat-item">
                  <span className="stat-label">Trang quét:</span>
                  <span className="stat-val" style={{ color: 'var(--primary)' }}>
                    {state?.stats?.pages_scanned ?? 0}
                  </span>
                </div>
                <div className="stat-item">
                  <span className="stat-label">Trùng bỏ qua:</span>
                  <span className="stat-val" style={{ color: 'var(--amber)' }}>
                    {state?.stats?.skipped_duplicate ?? 0}
                  </span>
                </div>
                <div className="stat-item">
                  <span className="stat-label">Từ chối / Lỗi:</span>
                  <span className="stat-val" style={{ color: 'var(--rose)' }}>
                    {state?.stats?.rejected_invalid ?? 0}/{state?.stats?.failed ?? 0}
                  </span>
                </div>
              </div>
              <span style={{ fontSize: 12, fontWeight: 600, color: 'var(--text-secondary)' }}>
                {progressPct}%
              </span>
            </div>
            <div className="progress-track">
              <div className="progress-fill" style={{ width: `${progressPct}%` }} />
            </div>
          </div>

          {/* Constraints Panel */}
          {showConstraints && (
            <div className="card constraints-card">
              <div className="card-header" style={{ marginBottom: 7 }}>
                <div className="card-title-group">
                  <ShieldCheck size={15} color="var(--primary)" />
                  <span className="card-title">Ràng buộc đang áp dụng</span>
                  <span style={{ fontSize: 11.5, color: 'var(--text-muted)' }}>
                    • Tự động kiểm tra trước khi tải & lưu
                  </span>
                </div>
              </div>
              <div className="constraints-list">
                <span className="pill pill-green">
                  <CheckCircle2 size={12} />
                  Chỉ form điền (loại dự thảo, nghị định, báo cáo, phụ lục, văn bản dài)
                </span>
                <span className="pill pill-green">
                  <CheckCircle2 size={12} />
                  PDF ≤ {state?.limits?.max_pdf_pages ?? 10} trang • ≤{' '}
                  {state?.limits?.max_file_mb ?? 2} MB
                </span>
                <span className="pill pill-blue">
                  <CheckCircle2 size={12} />
                  Chính thống (.gov.vn / vbpl.vn) • Kiểm định 5/5
                </span>
                <span className="pill pill-blue">
                  <CheckCircle2 size={12} />
                  Không cào trùng (URL + SHA-256 + ổ đĩa)
                </span>
                <span className="pill pill-neutral">
                  {state?.limits?.concurrency ?? 48} luồng • Cào đủ số lượng
                </span>
                <span className="pill pill-neutral">
                  Định dạng: {selectedTypeLabels.length ? selectedTypeLabels.join(', ') : 'Chưa chọn'}
                </span>
                <span className="pill pill-blue">
                  Điều kiện: {state?.saved_condition || 'Mọi form điền'}
                </span>
              </div>
            </div>
          )}

          {/* Toolbar */}
          <div className="toolbar">
            <div className="toolbar-group">
              {[
                { id: 'split', label: 'Tổng quan' },
                { id: 'terminal', label: 'Nhật ký' },
                { id: 'table', label: `Danh sách tệp (${filteredDocs.length})` },
                { id: 'convert', label: 'Chuyển sang TXT' },
                { id: 'db', label: 'Quản lý DB' },
              ].map((t) => (
                <button
                  key={t.id}
                  className={`chip ${viewMode === t.id ? 'active-blue' : ''}`}
                  onClick={() => setViewMode(t.id)}
                >
                  {t.label}
                </button>
              ))}
            </div>

            {viewMode !== 'terminal' && (
              <div className="toolbar-group">
                {[
                  { id: 'all', label: 'Tất cả' },
                  { id: 'pdf', label: 'PDF' },
                  { id: 'word', label: 'Word' },
                  { id: 'excel', label: 'Excel' },
                ].map((f) => (
                  <button
                    key={f.id}
                    className={`chip ${docTypeFilter === f.id ? 'active-green' : ''}`}
                    onClick={() => setDocTypeFilter(f.id)}
                  >
                    {f.label}
                  </button>
                ))}
                <div style={{ position: 'relative', display: 'flex', alignItems: 'center' }}>
                  <Search
                    size={13}
                    color="var(--text-muted)"
                    style={{ position: 'absolute', left: 9 }}
                  />
                  <input
                    className="input search-input"
                    style={{ paddingLeft: 28 }}
                    type="text"
                    placeholder="Tìm Bộ, số hiệu, tên tệp..."
                    value={searchQuery}
                    onChange={(e) => setSearchQuery(e.target.value)}
                  />
                </div>
              </div>
            )}
          </div>

          {/* Terminal + Table */}
          <div className="panels-container">
            {(viewMode === 'split' || viewMode === 'terminal') && (
              <div className={`card terminal-card ${viewMode === 'split' ? 'split' : 'full'}`}>
                <div className="card-header" style={{ marginBottom: 6 }}>
                  <span className="card-title">Nhật ký hoạt động</span>
                  <button className="btn btn-sm" onClick={handleClearLogs}>
                    <Trash2 size={12} />
                    Xóa log
                  </button>
                </div>
                <div className="terminal-body mono">
                  {(state?.logs || []).map((entry, idx) => (
                    <div key={idx} className={`log-line log-${entry.level}`}>
                      [{entry.timestamp}] [{entry.level}] {entry.message}
                    </div>
                  ))}
                  <div ref={logEndRef} />
                </div>
              </div>
            )}

            {(viewMode === 'split' || viewMode === 'table') && (
              <div className="card table-card">
                <div className="card-header" style={{ marginBottom: 6 }}>
                  <span className="card-title">
                    Biểu mẫu đã lưu đạt kiểm định ({state?.total_in_db ?? 0})
                  </span>
                </div>
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>Bộ / Cơ quan</th>
                        <th>Phân loại</th>
                        <th>Số hiệu</th>
                        <th>Tên tệp</th>
                        <th>Loại</th>
                        <th>Kiểm định</th>
                        <th>Dung lượng</th>
                        <th></th>
                      </tr>
                    </thead>
                    <tbody>
                      {filteredDocs.length === 0 ? (
                        <tr>
                          <td colSpan={8} className="empty-state">
                            Chưa có biểu mẫu nào phù hợp bộ lọc.
                          </td>
                        </tr>
                      ) : (
                        filteredDocs.map((doc) => {
                          const ext = (doc.file_ext || '').toUpperCase();
                          const pillClass =
                            ext === 'PDF'
                              ? 'pill-rose'
                              : ext === 'DOC' || ext === 'DOCX'
                              ? 'pill-blue'
                              : 'pill-green';
                          return (
                            <tr key={doc.id || doc.url}>
                              <td>{doc.ministry}</td>
                              <td style={{ color: 'var(--text-secondary)' }}>{doc.category}</td>
                              <td>{doc.decree_number}</td>
                              <td style={{ fontWeight: 500 }}>{doc.file_name}</td>
                              <td>
                                <span className={`pill ${pillClass}`}>{ext}</span>
                              </td>
                              <td style={{ color: 'var(--green)', fontSize: 12 }}>
                                {doc.inspection_status}
                              </td>
                              <td style={{ color: 'var(--text-secondary)', whiteSpace: 'nowrap' }}>
                                {(doc.file_size / 1024).toFixed(1)} KB
                              </td>
                              <td>
                                <button
                                  className="btn btn-sm"
                                  onClick={() => handleOpenFile(doc.file_path)}
                                >
                                  <ExternalLink size={12} />
                                  Mở
                                </button>
                              </td>
                            </tr>
                          );
                        })
                      )}
                    </tbody>
                  </table>
                </div>
              </div>
            )}

            {viewMode === 'convert' && (
              <div className="card table-card" style={{ gap: 12 }}>
                <div className="card-header" style={{ marginBottom: 0 }}>
                  <div className="card-title-group">
                    <FileText size={16} color="var(--primary)" />
                    <span className="card-title">
                      Chuyển sang TXT & Sắp xếp tự động theo nội dung
                    </span>
                  </div>
                  <span className="pill pill-blue">
                    Ưu tiên: Văn bản mẫu VN → Thông tư → Thông báo → Công văn → Quyết định...
                  </span>
                </div>

                {/* Folder picker & Run button */}
                <div
                  style={{
                    display: 'flex',
                    flexWrap: 'wrap',
                    gap: 10,
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    padding: 12,
                    borderRadius: 8,
                    background: 'var(--bg-inset)',
                    border: '1px solid var(--border)',
                  }}
                >
                  <div style={{ flex: 1, minWidth: 260 }}>
                    <div style={{ fontSize: 11.5, color: 'var(--text-muted)', marginBottom: 4 }}>
                      Thư mục chứa tài liệu muốn chuyển (.docx, .doc, .xlsx, .xls, .pdf, .txt):
                    </div>
                    <div className={`path-box mono ${state?.convert?.source_dir ? '' : 'empty'}`}>
                      {state?.convert?.source_dir || 'Chưa chọn thư mục muốn chuyển'}
                    </div>
                  </div>

                  <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
                    <button
                      className="btn"
                      disabled={Boolean(state?.convert?.is_converting)}
                      onClick={handleConvertPickFolder}
                    >
                      <FolderOpen size={14} />
                      Chọn thư mục
                    </button>
                    <button
                      className="btn"
                      style={{
                        background: 'var(--primary)',
                        color: '#fff',
                        border: 'none',
                        padding: '7px 14px',
                        fontWeight: 600,
                      }}
                      disabled={Boolean(state?.convert?.is_converting) || !state?.convert?.source_dir}
                      onClick={handleConvertRun}
                    >
                      <ArrowRightLeft size={14} />
                      {state?.convert?.is_converting
                        ? 'Đang đọc nội dung & chuyển...'
                        : 'Chuyển & Sắp xếp sang TXT'}
                    </button>
                  </div>
                </div>

                {/* Progress Bar for TXT conversion */}
                {(state?.convert?.is_converting || (state?.convert?.progress?.total ?? 0) > 0) && (
                  <div
                    style={{
                      padding: '10px 12px',
                      borderRadius: 8,
                      background: 'var(--bg-inset)',
                      border: '1px solid var(--border)',
                    }}
                  >
                    {(() => {
                      const proc = state?.convert?.progress?.processed ?? 0;
                      const tot = Math.max(1, state?.convert?.progress?.total ?? 0);
                      const pct = state?.convert?.progress?.total
                        ? Math.min(100, Math.round((proc / tot) * 100))
                        : 0;
                      const cur = state?.convert?.progress?.current_file || '';
                      return (
                        <>
                          <div className="stats-row" style={{ marginBottom: 6 }}>
                            <span style={{ fontSize: 12.5, fontWeight: 600, color: 'var(--text-primary)' }}>
                              {state?.convert?.is_converting
                                ? `Đang xử lý: ${proc}/${state?.convert?.progress?.total ?? 0} tệp`
                                : `Hoàn tất xử lý: ${proc}/${state?.convert?.progress?.total ?? 0} tệp`}
                              {cur && state?.convert?.is_converting ? (
                                <span style={{ fontWeight: 400, color: 'var(--text-muted)' }}>
                                  {' '}
                                  — {cur}
                                </span>
                              ) : null}
                            </span>
                            <span style={{ fontSize: 12.5, fontWeight: 700, color: 'var(--primary)' }}>
                              {pct}%
                            </span>
                          </div>
                          <div className="progress-track">
                            <div className="progress-fill" style={{ width: `${pct}%` }} />
                          </div>
                        </>
                      );
                    })()}
                  </div>
                )}

                {/* Result summary */}
                {state?.convert?.result && (
                  <>
                    <div
                      style={{
                        display: 'flex',
                        flexWrap: 'wrap',
                        gap: 10,
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        padding: '10px 12px',
                        borderRadius: 8,
                        background: 'var(--green-bg)',
                        border: '1px solid var(--green-border)',
                      }}
                    >
                      <div style={{ display: 'flex', flexDirection: 'column', gap: 3 }}>
                        <span style={{ fontSize: 12.5, fontWeight: 700, color: 'var(--green)' }}>
                          ✓ Đã chuyển {state.convert.result.total_converted} tệp mới
                          {state.convert.result.skipped_existing > 0
                            ? ` (bỏ qua ${state.convert.result.skipped_existing} tệp đã chuyển trước đó)`
                            : ''}{' '}
                          vào folder tổng:
                        </span>
                        <span className="mono" style={{ fontSize: 11.5, color: 'var(--text-primary)', wordBreak: 'break-all' }}>
                          {state.convert.result.master_dir}
                        </span>
                      </div>
                      <button className="btn btn-sm" onClick={handleOpenConvertMaster}>
                        <FolderOpen size={13} />
                        Mở folder tổng
                      </button>
                    </div>

                    <div className="constraints-list">
                      {(state.convert.result.category_counts || []).map((c) => (
                        <span key={c.label} className="pill pill-neutral">
                          {c.label}: <strong>{c.count}</strong>
                        </span>
                      ))}
                    </div>

                    <div className="table-wrap">
                      <table>
                        <thead>
                          <tr>
                            <th>STT</th>
                            <th>Nhóm ưu tiên</th>
                            <th>Số hiệu / Thông tư</th>
                            <th>Ngày phát hành</th>
                            <th>Tệp gốc</th>
                            <th>Tệp TXT đã sắp xếp</th>
                            <th>Ký tự</th>
                            <th></th>
                          </tr>
                        </thead>
                        <tbody>
                          {(state.convert.result.items || []).map((it) => (
                            <tr key={it.output_path}>
                              <td className="mono" style={{ fontWeight: 700, color: 'var(--primary)' }}>
                                #{String(it.order).padStart(3, '0')}
                              </td>
                              <td>
                                <span className="pill pill-blue">{it.category_label}</span>
                              </td>
                              <td style={{ fontWeight: 600, color: 'var(--text-primary)', whiteSpace: 'nowrap' }}>
                                {it.doc_number || 'Không rõ số hiệu'}
                              </td>
                              <td className="mono" style={{ whiteSpace: 'nowrap' }}>
                                {it.release_date}
                              </td>
                              <td>{it.source_name}</td>
                              <td className="mono" style={{ fontSize: 11.5 }}>
                                {it.category_folder}/{it.output_name}
                              </td>
                              <td style={{ color: 'var(--text-secondary)', whiteSpace: 'nowrap' }}>
                                {it.char_count.toLocaleString()}
                              </td>
                              <td>
                                <button
                                  className="btn btn-sm"
                                  onClick={() => handleOpenFile(it.output_path)}
                                >
                                  <ExternalLink size={12} />
                                  Mở
                                </button>
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </>
                )}
              </div>
            )}

            {viewMode === 'db' && (
              <div className="card table-card" style={{ gap: 12 }}>
                <div className="card-header" style={{ marginBottom: 0 }}>
                  <div className="card-title-group">
                    <Database size={16} color="var(--primary)" />
                    <span className="card-title">Quản lý & Xóa dữ liệu SQLite</span>
                  </div>
                  <span className="pill pill-neutral mono" style={{ fontSize: 11 }}>
                    {state?.db_info?.path || 'gov_crawler.db'}
                  </span>
                </div>

                {/* DB Stats */}
                <div className="stats-items" style={{ padding: '6px 10px', background: 'var(--bg-inset)', borderRadius: 8, border: '1px solid var(--border)' }}>
                  <div className="stat-item">
                    <span className="stat-label">Tài liệu trong DB:</span>
                    <span className="stat-val" style={{ color: 'var(--primary)' }}>
                      {state?.total_in_db ?? 0}
                    </span>
                  </div>
                  <div className="stat-item">
                    <span className="stat-label">Nhật ký trong DB:</span>
                    <span className="stat-val" style={{ color: 'var(--text-secondary)' }}>
                      {state?.db_info?.log_count ?? 0}
                    </span>
                  </div>
                  <div className="stat-item">
                    <span className="stat-label">Dung lượng DB:</span>
                    <span className="stat-val" style={{ color: 'var(--text-secondary)' }}>
                      {((state?.db_info?.size_bytes ?? 0) / 1024).toFixed(1)} KB
                    </span>
                  </div>
                </div>

                {/* Delete Controls */}
                <div
                  style={{
                    display: 'flex',
                    flexDirection: 'column',
                    gap: 10,
                    padding: 12,
                    borderRadius: 8,
                    background: 'var(--rose-bg)',
                    border: '1px solid var(--rose-border)',
                  }}
                >
                  <label className="format-check" style={{ fontWeight: 500, color: 'var(--text-primary)' }}>
                    <input
                      type="checkbox"
                      disabled={isRunning}
                      checked={deleteFilesOnDisk}
                      onChange={(e) => setDeleteFilesOnDisk(e.target.checked)}
                    />
                    Xóa luôn các tệp đã tải trên ổ đĩa khi xóa dữ liệu trong DB
                  </label>

                  <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, alignItems: 'center' }}>
                    {confirmAction ? (
                      <>
                        <span style={{ display: 'inline-flex', alignItems: 'center', gap: 5, fontSize: 12.5, fontWeight: 600, color: 'var(--rose)' }}>
                          <AlertTriangle size={14} />
                          {confirmAction === 'clear-docs' && 'Xác nhận xóa toàn bộ tài liệu trong DB?'}
                          {confirmAction === 'clear-logs' && 'Xác nhận xóa toàn bộ nhật ký trong DB?'}
                          {confirmAction === 'reset-all' && 'Xác nhận đặt lại toàn bộ DB (tài liệu + log + cài đặt)?'}
                        </span>
                        <button
                          className="btn btn-sm"
                          style={{ background: 'var(--rose-btn)', color: '#fff', border: 'none' }}
                          disabled={isRunning}
                          onClick={() => handleDbBulkAction(confirmAction)}
                        >
                          Xác nhận xóa
                        </button>
                        <button
                          className="btn btn-sm"
                          onClick={() => setConfirmAction(null)}
                        >
                          Hủy
                        </button>
                      </>
                    ) : (
                      <>
                        <button
                          className="btn"
                          style={{ borderColor: 'var(--rose-border)', color: 'var(--rose)' }}
                          disabled={isRunning || (state?.total_in_db ?? 0) === 0}
                          onClick={() => setConfirmAction('clear-docs')}
                        >
                          <Trash2 size={13} />
                          Xóa toàn bộ tài liệu DB
                        </button>
                        <button
                          className="btn"
                          style={{ borderColor: 'var(--rose-border)', color: 'var(--rose)' }}
                          disabled={isRunning}
                          onClick={() => setConfirmAction('clear-logs')}
                        >
                          <Trash2 size={13} />
                          Xóa nhật ký DB
                        </button>
                        <button
                          className="btn"
                          style={{ background: 'var(--rose-btn)', color: '#fff', border: 'none' }}
                          disabled={isRunning}
                          onClick={() => setConfirmAction('reset-all')}
                        >
                          <Trash2 size={13} />
                          Đặt lại toàn bộ DB
                        </button>
                      </>
                    )}
                  </div>
                </div>

                {/* Per-row delete table */}
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>ID</th>
                        <th>Bộ / Cơ quan</th>
                        <th>Tên tệp</th>
                        <th>Loại</th>
                        <th>Dung lượng</th>
                        <th>Xóa khỏi DB</th>
                      </tr>
                    </thead>
                    <tbody>
                      {filteredDocs.length === 0 ? (
                        <tr>
                          <td colSpan={6} className="empty-state">
                            Không có bản ghi nào trong CSDL.
                          </td>
                        </tr>
                      ) : (
                        filteredDocs.map((doc) => (
                          <tr key={doc.id}>
                            <td className="mono" style={{ color: 'var(--text-muted)' }}>
                              #{doc.id}
                            </td>
                            <td>{doc.ministry}</td>
                            <td style={{ fontWeight: 500 }}>{doc.file_name}</td>
                            <td>
                              <span className="pill pill-neutral">
                                {(doc.file_ext || '').toUpperCase()}
                              </span>
                            </td>
                            <td style={{ color: 'var(--text-secondary)', whiteSpace: 'nowrap' }}>
                              {(doc.file_size / 1024).toFixed(1)} KB
                            </td>
                            <td>
                              <button
                                className="btn btn-sm"
                                style={{ color: 'var(--rose)', borderColor: 'var(--rose-border)' }}
                                disabled={isRunning}
                                onClick={() => handleDeleteDoc(doc.id)}
                              >
                                <Trash2 size={12} />
                                Xóa
                              </button>
                            </td>
                          </tr>
                        ))
                      )}
                    </tbody>
                  </table>
                </div>
              </div>
            )}
          </div>
        </main>
      </div>
    </div>
  );
}


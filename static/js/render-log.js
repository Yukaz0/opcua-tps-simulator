import { request, toast } from "./api.js";
import { esc, formatTime, store } from "./store.js";

const LOG_CATS = ["Semua", "control", "session", "tps", "system", "error"];

export function renderLog(root, onSnap) {
  const s = store.state;
  if (!s) return;
  const cfg = s.settings || {};
  const logs = (s.log || []).filter(
    (entry) => store.logCategory === "Semua" || entry.category === store.logCategory
  );

  root.innerHTML = `
    <div class="section-head">
      <div>
        <h1>Log protokol &amp; konfigurasi server</h1>
        <p class="section-sub">Riwayat write, sesi autentikasi, pengaturan keamanan OPC UA, serta ekspor/impor.</p>
      </div>
    </div>

    <div class="log-split">
      <div class="panel">
        <div class="device-card__top">
          <h2>Log kejadian</h2>
          <button type="button" class="btn btn--sm" id="clear-log-btn">Bersihkan log</button>
        </div>
        <div class="filter-chips">
          ${LOG_CATS.map(
            (c) =>
              `<button type="button" class="chip-btn" data-log-cat="${c}" aria-pressed="${
                store.logCategory === c
              }">${c}</button>`
          ).join("")}
        </div>
        ${
          logs.length === 0
            ? `<div class="empty-state">
                <p>Belum ada catatan log pada kategori "${esc(store.logCategory)}".</p>
                <button type="button" class="btn" id="reset-log-cat">Tampilkan semua log</button>
              </div>`
            : `<ul class="log-list">
                ${logs
                  .map(
                    (l) => `
                    <li class="log-row" data-ok="${l.ok}">
                      <span class="num device-card__meta">${formatTime(l.time_ms)}</span>
                      <span class="state-pill">${esc(l.category)}</span>
                      <span>${esc(l.text)}</span>
                    </li>`
                  )
                  .join("")}
              </ul>`
        }
      </div>

      <div class="panel">
        <h2>Pengaturan server OPC UA</h2>
        <form id="settings-form" style="display:grid; gap:var(--space-sm)">
          <div class="field-grid">
            <div class="field">
              <label for="s-ip">IP bind</label>
              <input id="s-ip" name="bind_ip" class="input num" value="${esc(cfg.bind_ip)}">
            </div>
            <div class="field">
              <label for="s-port">Port OPC UA</label>
              <input id="s-port" name="port" class="input num" type="number" min="1" max="65535" value="${cfg.port}" ${
                s.locked_port ? "disabled" : ""
              }>
            </div>
          </div>
          <div class="field">
            <label for="s-app">Application URI</label>
            <input id="s-app" name="application_uri" class="input num" value="${esc(cfg.application_uri)}">
          </div>
          <div class="field">
            <label for="s-ns">Namespace URI (ns=2)</label>
            <input id="s-ns" name="namespace_uri" class="input num" value="${esc(cfg.namespace_uri)}">
          </div>
          <div class="field-grid">
            <div class="field">
              <label for="s-user">Username opsional</label>
              <input id="s-user" name="username" class="input" value="${esc(cfg.username)}">
            </div>
            <div class="field">
              <label for="s-pw">Password (kosong = nonaktif)</label>
              <input id="s-pw" name="password" class="input" type="password" value="${esc(cfg.password)}">
            </div>
          </div>
          <label><input type="checkbox" name="security_basic256sha256" ${
            cfg.security_basic256sha256 ? "checked" : ""
          }> Aktifkan SecurityPolicy Basic256Sha256 (Sign &amp; SignAndEncrypt)</label>
          <label><input type="checkbox" name="allow_anonymous" ${
            cfg.allow_anonymous ? "checked" : ""
          }> Izinkan login Anonymous</label>
          <label><input type="checkbox" name="coerce_numeric_writes" ${
            cfg.coerce_numeric_writes ? "checked" : ""
          }> Konversi tipe angka otomatis saat Write</label>

          <div class="btn-row">
            <button type="submit" class="btn btn--primary">Simpan &amp; restart server</button>
            <button type="button" class="btn" id="pki-regen-btn">Buat ulang sertifikat PKI</button>
          </div>
        </form>

        <h3 style="margin-top: var(--space-sm)">Konfigurasi &amp; Integrasi FEP</h3>
        <div class="btn-row">
          <a class="btn" href="/api/config/export">Ekspor JSON</a>
          <a class="btn" href="/api/config/template">Template JSON</a>
          <button type="button" class="btn" id="import-json-btn">Impor JSON</button>
          <a class="btn btn--primary" href="/api/config/export-sql">Unduh seed SQL FEP</a>
          <input type="file" id="import-json-input" accept=".json,application/json" hidden>
        </div>
      </div>
    </div>
  `;

  root.querySelectorAll("[data-log-cat]").forEach((btn) => {
    btn.onclick = () => {
      store.logCategory = btn.dataset.logCat;
      renderLog(root, onSnap);
    };
  });

  const resetLog = document.getElementById("reset-log-cat");
  if (resetLog) {
    resetLog.onclick = () => {
      store.logCategory = "Semua";
      renderLog(root, onSnap);
    };
  }

  document.getElementById("clear-log-btn").onclick = async () => {
    onSnap(await request("/api/log", { method: "DELETE" }));
  };

  document.getElementById("settings-form").onsubmit = async (ev) => {
    ev.preventDefault();
    const fd = new FormData(ev.currentTarget);
    const payload = {
      bind_ip: String(fd.get("bind_ip")).trim(),
      port: s.locked_port || Number(fd.get("port")),
      application_name: cfg.application_name,
      application_uri: String(fd.get("application_uri")).trim(),
      namespace_uri: String(fd.get("namespace_uri")).trim(),
      security_basic256sha256: fd.get("security_basic256sha256") === "on",
      allow_anonymous: fd.get("allow_anonymous") === "on",
      username: String(fd.get("username")).trim(),
      password: String(fd.get("password")),
      coerce_numeric_writes: fd.get("coerce_numeric_writes") === "on",
    };
    try {
      onSnap(await request("/api/settings", { method: "POST", body: JSON.stringify(payload) }));
      toast("Pengaturan disimpan dan server direstart");
    } catch (err) {
      toast(err.message, true);
    }
  };

  document.getElementById("pki-regen-btn").onclick = async () => {
    try {
      onSnap(await request("/api/pki/generate", { method: "POST", body: "{}" }));
      toast("Sertifikat PKI baru dibuat");
    } catch (err) {
      toast(err.message, true);
    }
  };

  const fileInput = document.getElementById("import-json-input");
  document.getElementById("import-json-btn").onclick = () => fileInput.click();
  fileInput.onchange = async () => {
    const file = fileInput.files?.[0];
    if (!file) return;
    try {
      const text = await file.text();
      onSnap(await request("/api/config/import", { method: "POST", body: text }));
      toast("Konfigurasi diimpor");
    } catch (err) {
      toast(err.message, true);
    } finally {
      fileInput.value = "";
    }
  };
}

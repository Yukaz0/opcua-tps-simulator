import { request, toast } from "./api.js";
import { esc, store } from "./store.js";

const PRESETS = [
  { label: "1.000 nilai/dtk", bulk_nodes: 200, ioa_base: 10000, extra_rtus: 0, port_base: 50000, nodes_per_rtu: 20, change_rate_hz: 5, chaos_drop_pct: 0 },
  { label: "10.000 nilai/dtk", bulk_nodes: 1000, ioa_base: 10000, extra_rtus: 0, port_base: 50000, nodes_per_rtu: 20, change_rate_hz: 10, chaos_drop_pct: 0 },
  { label: "25.000 nilai/dtk", bulk_nodes: 2500, ioa_base: 10000, extra_rtus: 0, port_base: 50000, nodes_per_rtu: 20, change_rate_hz: 10, chaos_drop_pct: 0 },
  { label: "Multi-RTU 20x20", bulk_nodes: 0, ioa_base: 10000, extra_rtus: 20, port_base: 50000, nodes_per_rtu: 20, change_rate_hz: 2, chaos_drop_pct: 0 },
];

export function renderTps(root, onSnap) {
  const s = store.state;
  if (!s || !s.tps) return;
  const t = s.tps;
  const m = t.metrics || {};
  const cfg = t.config || {};
  const target = (cfg.bulk_nodes + cfg.extra_rtus * cfg.nodes_per_rtu) * cfg.change_rate_hz;

  root.innerHTML = `
    <div class="section-head">
      <div>
        <h1>Generator beban TPS OPC UA</h1>
        <p class="section-sub">Pembangkit mutasi nilai berkecepatan tinggi pada node bulk dan pool virtual RTU multi-port.</p>
      </div>
      <div class="btn-row">
        <button type="button" class="btn btn--sm" id="tps-pause-trace">${
          store.tracePaused ? "Lanjutkan grafik" : "Jeda grafik"
        }</button>
      </div>
    </div>

    <div class="tps-hero">
      <div class="tps-stats">
        <div class="stat-cell">
          <span class="stat-label">Nilai terkirim / dtk</span>
          <span class="stat-value stat-value--hero num">${Math.round(m.delivered_per_s || 0)}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-label">Nilai dibangkitkan / dtk</span>
          <span class="stat-value num">${Math.round(m.generated_per_s || 0)}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-label">Target skenario / dtk</span>
          <span class="stat-value num">${Math.round(target)}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-label">Publish / dtk</span>
          <span class="stat-value num">${(m.publish_per_s || 0).toFixed(1)}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-label">Monitored items</span>
          <span class="stat-value num">${m.monitored_items_open || 0}</span>
        </div>
        <div class="stat-cell">
          <span class="stat-label">CPU &amp; Memori</span>
          <span class="stat-value num">${(m.cpu_pct || 0).toFixed(1)}% / ${(m.rss_mb || 0).toFixed(1)} MB</span>
        </div>
      </div>

      <div class="trace-wrap">
        ${renderTraceSvg(store.tracePaused ? store._frozenHistory || t.history : t.history)}
      </div>
    </div>

    <div class="panel" style="margin-top: var(--space-md)">
      <div class="btn-row">
        <span>Preset cepat:</span>
        ${PRESETS.map(
          (p, i) => `<button type="button" class="btn btn--sm" data-preset="${i}">${esc(p.label)}</button>`
        ).join("")}
      </div>

      <form id="tps-form">
        <div class="field-grid">
          <div class="field">
            <label for="tps-bulk">Bulk node server utama (ns=2)</label>
            <input id="tps-bulk" name="bulk_nodes" class="input num" type="number" min="0" max="20000" value="${cfg.bulk_nodes ?? 200}">
          </div>
          <div class="field">
            <label for="tps-ioa">IOA awal bulk node</label>
            <input id="tps-ioa" name="ioa_base" class="input num" type="number" min="1" value="${cfg.ioa_base ?? 10000}">
          </div>
          <div class="field">
            <label for="tps-rtus">Virtual RTU tambahan</label>
            <input id="tps-rtus" name="extra_rtus" class="input num" type="number" min="0" max="500" value="${cfg.extra_rtus ?? 0}">
          </div>
          <div class="field">
            <label for="tps-port">Port awal virtual RTU</label>
            <input id="tps-port" name="port_base" class="input num" type="number" min="1024" max="65535" value="${cfg.port_base ?? 50000}">
          </div>
          <div class="field">
            <label for="tps-nodes">Node per virtual RTU</label>
            <input id="tps-nodes" name="nodes_per_rtu" class="input num" type="number" min="1" max="500" value="${cfg.nodes_per_rtu ?? 20}">
          </div>
          <div class="field">
            <label for="tps-hz">Frekuensi perubahan (Hz)</label>
            <input id="tps-hz" name="change_rate_hz" class="input num" type="number" min="0" max="200" step="0.5" value="${cfg.change_rate_hz ?? 10}">
          </div>
          <div class="field">
            <label for="tps-chaos">Chaos putus koneksi (%)</label>
            <input id="tps-chaos" name="chaos_drop_pct" class="input num" type="number" min="0" max="100" step="1" value="${cfg.chaos_drop_pct ?? 0}">
          </div>
        </div>
        <div class="btn-row" style="margin-top: var(--space-md)">
          <button type="submit" class="btn btn--primary">${t.running ? "Terapkan &amp; mulai ulang" : "Mulai TPS"}</button>
          <button type="button" class="btn btn--danger" id="tps-stop" ${!t.running ? "disabled" : ""}>Hentikan TPS</button>
          <button type="button" class="btn" id="tps-burst" ${!t.running ? "disabled" : ""}>Kirim burst 5.000 nilai</button>
        </div>
      </form>

      ${
        t.active_rtu_ports && t.active_rtu_ports.length > 0
          ? `<p class="device-card__meta num">Port virtual RTU aktif: ${t.active_rtu_ports[0]}..${
              t.active_rtu_ports[t.active_rtu_ports.length - 1]
            } (${t.active_rtu_ports.length} endpoint)</p>`
          : ""
      }
    </div>
  `;

  if (!store.tracePaused) {
    store._frozenHistory = t.history;
  }

  document.getElementById("tps-pause-trace").onclick = () => {
    store.tracePaused = !store.tracePaused;
    renderTps(root, onSnap);
  };

  root.querySelectorAll("[data-preset]").forEach((btn) => {
    btn.onclick = async () => {
      const preset = PRESETS[Number(btn.dataset.preset)];
      try {
        onSnap(await request("/api/tps/start", { method: "POST", body: JSON.stringify(preset) }));
        toast(`Preset ${preset.label} aktif`);
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  document.getElementById("tps-form").onsubmit = async (ev) => {
    ev.preventDefault();
    const fd = new FormData(ev.currentTarget);
    const payload = {
      bulk_nodes: Number(fd.get("bulk_nodes")),
      ioa_base: Number(fd.get("ioa_base")),
      extra_rtus: Number(fd.get("extra_rtus")),
      port_base: Number(fd.get("port_base")),
      nodes_per_rtu: Number(fd.get("nodes_per_rtu")),
      change_rate_hz: Number(fd.get("change_rate_hz")),
      chaos_drop_pct: Number(fd.get("chaos_drop_pct") || 0),
    };
    try {
      onSnap(await request("/api/tps/start", { method: "POST", body: JSON.stringify(payload) }));
      toast("Generator TPS dijalankan");
    } catch (err) {
      toast(err.message, true);
    }
  };

  document.getElementById("tps-stop").onclick = async () => {
    onSnap(await request("/api/tps/stop", { method: "POST", body: "{}" }));
    toast("Generator TPS dihentikan");
  };

  document.getElementById("tps-burst").onclick = async () => {
    try {
      onSnap(await request("/api/tps/burst", { method: "POST", body: JSON.stringify({ count: 5000 }) }));
      toast("Burst 5.000 mutasi terkirim");
    } catch (err) {
      toast(err.message, true);
    }
  };
}

function renderTraceSvg(history) {
  const list = history || [];
  if (list.length < 2) {
    return `<p class="device-card__meta">Menunggu sampel TPS (1 Hz)…</p><svg class="trace-svg" viewBox="0 0 1200 200" preserveAspectRatio="none" role="img" aria-label="Grafik throughput TPS"></svg>`;
  }
  const w = 1200;
  const h = 200;
  const pad = 12;
  const maxVal = Math.max(
    10,
    ...list.map((d) => Math.max(d.generated_per_s || 0, d.delivered_per_s || 0))
  );
  const toPts = (key) =>
    list
      .map((d, i) => {
        const x = pad + (i / (list.length - 1)) * (w - pad * 2);
        const y = h - pad - ((d[key] || 0) / maxVal) * (h - pad * 2);
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");

  return `
    <div class="trace-legend">
      <span><i style="background:var(--color-accent)"></i>Terkirim</span>
      <span><i style="background:var(--color-water)"></i>Dibangkitkan</span>
      <span class="num">Puncak ${Math.round(maxVal)} nilai/dtk</span>
    </div>
    <svg class="trace-svg" viewBox="0 0 ${w} ${h}" preserveAspectRatio="none" role="img" aria-label="Grafik throughput nilai dibangkitkan dan terkirim">
      <polyline fill="none" vector-effect="non-scaling-stroke" stroke="var(--color-water)" stroke-width="2" points="${toPts("generated_per_s")}" />
      <polyline fill="none" vector-effect="non-scaling-stroke" stroke="var(--color-accent)" stroke-width="2.5" points="${toPts("delivered_per_s")}" />
    </svg>
  `;
}

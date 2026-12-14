import { request, toast } from "./api.js";
import { esc, store } from "./store.js";

const ROLES = [
  ["telemetry", "Telemetry (AI)"],
  ["telesignal", "Telesignal (BI/DI)"],
  ["counter", "Counter"],
  ["breaker_status", "Status CB / LBS"],
  ["breaker_command", "Kontrol CB / LBS"],
  ["local_remote", "Saklar Local / Remote"],
  ["tap_position", "Tap Changer Trafo"],
  ["setpoint", "Setpoint Analog"],
];

const DATA_TYPES = ["double", "float", "int32", "uint32", "boolean", "string"];

let editingId = null;

export function openPointDialog(point, onDone) {
  const dlg = document.getElementById("point-dialog");
  const fields = document.getElementById("dialog-fields");
  const title = document.getElementById("dialog-title");
  if (!dlg || !fields || !title) return;

  editingId = point ? point.id : null;
  title.textContent = point ? `Ubah node: ${point.tag}` : "Tambah node OPC UA";

  const folders = (store.state?.folders || ["Umum"]);
  const p = point || {
    folder: folders[0] || "Umum",
    name: "",
    namespace: 2,
    ioa: "",
    tag: "",
    data_type: "double",
    access: "read_only",
    role: { kind: "telemetry" },
    value: 0,
    unit: "",
    quality: "good",
    sim: null,
  };
  const roleKind = p.role?.kind || "telemetry";

  fields.innerHTML = `
    <div class="field-grid">
      <div class="field">
        <label for="f-name">Nama tampilan</label>
        <input id="f-name" name="name" class="input" required value="${esc(p.name)}">
      </div>
      <div class="field">
        <label for="f-folder">Folder Address Space</label>
        <input id="f-folder" name="folder" class="input" list="folder-list" required value="${esc(p.folder)}">
        <datalist id="folder-list">${folders.map((f) => `<option value="${esc(f)}">`).join("")}</datalist>
      </div>
      <div class="field">
        <label for="f-tag">Tag string (ns=2;s=...)</label>
        <input id="f-tag" name="tag" class="input num" required value="${esc(p.tag)}" placeholder="FEEDER1.Voltage">
      </div>
      <div class="field">
        <label for="f-ioa">IOA numerik opsional (ns=2;i=...)</label>
        <input id="f-ioa" name="ioa" class="input num" type="number" min="1" value="${p.ioa ?? ""}">
      </div>
      <div class="field">
        <label for="f-dt">Tipe data OPC UA</label>
        <select id="f-dt" name="data_type" class="select">
          ${DATA_TYPES.map((dt) => `<option value="${dt}" ${p.data_type === dt ? "selected" : ""}>${dt}</option>`).join("")}
        </select>
      </div>
      <div class="field">
        <label for="f-access">Akses tulis</label>
        <select id="f-access" name="access" class="select">
          <option value="read_only" ${p.access === "read_only" ? "selected" : ""}>Read only</option>
          <option value="read_write" ${p.access === "read_write" ? "selected" : ""}>Read &amp; write</option>
        </select>
      </div>
      <div class="field">
        <label for="f-role">Peran perangkat</label>
        <select id="f-role" name="role_kind" class="select">
          ${ROLES.map(([k, lbl]) => `<option value="${k}" ${roleKind === k ? "selected" : ""}>${lbl}</option>`).join("")}
        </select>
      </div>
      <div class="field">
        <label for="f-val">Nilai awal</label>
        <input id="f-val" name="value" class="input num" value="${esc(p.value)}">
      </div>
      <div class="field">
        <label for="f-unit">Satuan</label>
        <input id="f-unit" name="unit" class="input" value="${esc(p.unit)}" placeholder="kV, A, MW, Hz">
      </div>
      <div class="field">
        <label for="f-sim-mode">Simulasi otomatis</label>
        <select id="f-sim-mode" name="sim_mode" class="select">
          <option value="">Nonaktif</option>
          <option value="random" ${p.sim?.mode === "random" ? "selected" : ""}>Random walk</option>
          <option value="sine" ${p.sim?.mode === "sine" ? "selected" : ""}>Gelombang sinus</option>
          <option value="ramp" ${p.sim?.mode === "ramp" ? "selected" : ""}>Ramp linear</option>
          <option value="toggle" ${p.sim?.mode === "toggle" ? "selected" : ""}>Toggle</option>
        </select>
      </div>
      <div class="field">
        <label for="f-sim-min">Simulasi min</label>
        <input id="f-sim-min" name="sim_min" class="input num" type="number" step="any" value="${p.sim?.min ?? 0}">
      </div>
      <div class="field">
        <label for="f-sim-max">Simulasi max</label>
        <input id="f-sim-max" name="sim_max" class="input num" type="number" step="any" value="${p.sim?.max ?? 100}">
      </div>
      <div class="field">
        <label for="f-sim-period">Periode simulasi (dtk)</label>
        <input id="f-sim-period" name="sim_period" class="input num" type="number" step="any" min="0.1" value="${p.sim?.period_s ?? 10}">
      </div>
    </div>
    <p id="dialog-err" class="device-card__meta" style="color: var(--color-error)" hidden></p>
  `;

  const form = document.getElementById("point-form");
  const errEl = document.getElementById("dialog-err");
  form.onsubmit = async (ev) => {
    ev.preventDefault();
    const fd = new FormData(form);
    const ioaRaw = String(fd.get("ioa") || "").trim();
    const dt = String(fd.get("data_type"));
    const valRaw = String(fd.get("value") ?? "0");
    const val = dt === "string" ? valRaw : Number(valRaw);
    const simMode = String(fd.get("sim_mode") || "");
    const rk = String(fd.get("role_kind"));
    let role = { kind: rk };
    if (point && point.role && point.role.kind === rk) {
      role = point.role;
    } else if (rk === "breaker_command") {
      role = { kind: "breaker_command", travel_ms: 1500, local: false, command_mode: "single_operate" };
    } else if (rk === "tap_position") {
      role = { kind: "tap_position", min_tap: 1, max_tap: 17, nominal_tap: 9, nominal_kv: 20, step_pct: 1.25, travel_ms: 800 };
    }

    const payload = {
      folder: String(fd.get("folder") || "Umum").trim(),
      name: String(fd.get("name") || "").trim(),
      namespace: 2,
      ioa: ioaRaw ? Number(ioaRaw) : null,
      tag: String(fd.get("tag") || "").trim(),
      data_type: dt,
      access: String(fd.get("access")),
      role,
      value: val,
      unit: String(fd.get("unit") || "").trim(),
      quality: p.quality || "good",
      sim: simMode
        ? {
            mode: simMode,
            min: Number(fd.get("sim_min") || 0),
            max: Number(fd.get("sim_max") || 100),
            period_s: Number(fd.get("sim_period") || 10),
          }
        : null,
    };

    try {
      const snap = editingId
        ? await request(`/api/points/${editingId}`, { method: "PUT", body: JSON.stringify(payload) })
        : await request("/api/points", { method: "POST", body: JSON.stringify(payload) });
      dlg.close();
      onDone(snap);
      toast(editingId ? "Node diperbarui" : "Node ditambahkan");
    } catch (err) {
      errEl.textContent = err.message;
      errEl.hidden = false;
    }
  };

  document.getElementById("dialog-close").onclick = () => dlg.close();
  document.getElementById("dialog-cancel").onclick = () => dlg.close();
  dlg.showModal();
}

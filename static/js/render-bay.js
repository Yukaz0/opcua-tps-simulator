import { request, toast } from "./api.js";
import { openPointDialog } from "./dialogs.js";
import { esc, isLocalPoint, pointById, store } from "./store.js";

const QUALITIES = [
  ["good", "Good"],
  ["good_local_override", "GoodLocalOverride"],
  ["uncertain", "Uncertain"],
  ["uncertain_last_usable", "UncertainLastUsable"],
  ["bad", "Bad"],
  ["bad_sensor_failure", "BadSensorFailure"],
  ["bad_comm_error", "BadCommError"],
  ["bad_out_of_service", "BadOutOfService"],
];

function posMeta(val, isBool) {
  if (isBool) {
    return Number(val) !== 0 ? ["close", "CLOSE"] : ["open", "OPEN"];
  }
  const n = Math.round(Number(val));
  if (n === 0) return ["inter", "INTERMEDIATE (0)"];
  if (n === 1) return ["open", "OPEN (1)"];
  if (n === 2) return ["close", "CLOSE (2)"];
  return ["bad", "BAD (3)"];
}

export function renderBay(root, onSnap) {
  const s = store.state;
  if (!s) return;

  const points = s.points || [];
  const breakers = points.filter((p) => p.role?.kind === "breaker_command");
  const taps = points.filter((p) => p.role?.kind === "tap_position");
  const relayGroups = new Map();
  for (const p of points) {
    if (p.role?.kind === "relay_setting") {
      const g = p.role.relay_group;
      if (!relayGroups.has(g)) relayGroups.set(g, {});
      relayGroups.get(g)[p.role.param] = p;
    }
  }

  const folders = ["Semua", ...new Set(points.map((p) => p.folder))];
  const fieldPoints = points.filter((p) => {
    const k = p.role?.kind;
    if (["breaker_command", "tap_position", "relay_setting"].includes(k)) return false;
    if (store.folderFilter !== "Semua" && p.folder !== store.folderFilter) return false;
    if (store.search) {
      const q = store.search.toLowerCase();
      return (
        p.name.toLowerCase().includes(q) ||
        p.tag.toLowerCase().includes(q) ||
        String(p.ioa || "").includes(q)
      );
    }
    return true;
  });

  root.innerHTML = `
    <div class="section-head">
      <div>
        <h1>Perangkat gardu induk</h1>
        <p class="section-sub">Simulasi switchgear, tap changer, proteksi relay, dan nilai pengukuran lapangan OPC UA.</p>
      </div>
    </div>

    <div class="device-grid" id="switchgear-grid">
      ${breakers.map((cmd) => renderBreakerCard(cmd)).join("")}
      ${taps.map((tap) => renderTapCard(tap)).join("")}
      ${Array.from(relayGroups.entries()).map(([g, parts]) => renderRelayCard(g, parts)).join("")}
    </div>

    <div class="toolbar">
      <div class="filter-chips" role="group" aria-label="Filter folder">
        ${folders
          .map(
            (f) =>
              `<button type="button" class="chip-btn" data-folder="${esc(f)}" aria-pressed="${
                store.folderFilter === f
              }">${esc(f)}</button>`
          )
          .join("")}
      </div>
      <div class="field">
        <label class="visually-hidden" for="bay-search">Cari point</label>
        <input id="bay-search" class="input" type="search" placeholder="Cari nama, tag, atau IOA" value="${esc(
          store.search
        )}">
      </div>
    </div>

    <div class="table-wrap" id="field-table-wrap">
      ${
        fieldPoints.length === 0
          ? `<div class="empty-state">
              <p>Tidak ada point lapangan pada filter "${esc(store.folderFilter)}".</p>
              <button type="button" class="btn btn--primary" id="bay-reset-filter">Tampilkan semua point</button>
            </div>`
          : `<table class="ruled-table">
              <thead>
                <tr>
                  <th>Nama &amp; folder</th>
                  <th>NodeId OPC UA</th>
                  <th>Nilai</th>
                  <th>StatusCode</th>
                  <th>Aksi</th>
                </tr>
              </thead>
              <tbody>
                ${fieldPoints.map((p) => renderFieldRow(p)).join("")}
              </tbody>
            </table>`
      }
    </div>
  `;

  wireBayEvents(root, onSnap);
}

function renderBreakerCard(cmd) {
  const fb = cmd.role.feedback_id != null ? pointById(cmd.role.feedback_id) : null;
  const lr = cmd.role.lr_id != null ? pointById(cmd.role.lr_id) : null;
  const local = isLocalPoint(cmd);
  const statusPt = fb || cmd;
  const [pos, posLabel] = posMeta(statusPt.value, statusPt.data_type === "boolean");

  return `
    <article class="device-card">
      <div class="device-card__top">
        <div>
          <h2 class="device-card__title">${esc(cmd.name.replace(" Command", ""))}</h2>
          <div class="device-card__meta num">ns=${cmd.namespace};s=${esc(cmd.tag)}${
            cmd.ioa != null ? ` (i=${cmd.ioa})` : ""
          }</div>
        </div>
        <span class="state-pill" data-pos="${pos}">${esc(posLabel)}</span>
      </div>

      <div class="btn-row">
        ${
          fb
            ? `<button type="button" class="btn btn--sm" data-set-val="${fb.id}:1">Open</button>
               <button type="button" class="btn btn--sm" data-set-val="${fb.id}:2">Close</button>
               <button type="button" class="btn btn--sm" data-set-val="${fb.id}:0">Inter</button>`
            : ""
        }
        <button type="button" class="btn btn--sm btn--primary" data-write-sim="${cmd.id}:${
          pos === "open" ? 1 : 0
        }">${pos === "open" ? "Uji Close" : "Uji Open"}</button>
      </div>

      <div class="btn-row">
        <button type="button" class="btn btn--sm" data-toggle-lr="${
          lr ? lr.id : cmd.id
        }" data-lr-has-node="${Boolean(lr)}">Mode: ${local ? "LOCAL (blokir)" : "REMOTE"}</button>
        <span class="device-card__meta num">Travel ${cmd.role.travel_ms || 0} ms</span>
        <button type="button" class="btn btn--sm" data-edit-point="${cmd.id}">Edit</button>
      </div>
    </article>
  `;
}

function renderTapCard(tap) {
  const ratio = tap.role.ratio_id != null ? pointById(tap.role.ratio_id) : null;
  const cur = Math.round(Number(tap.value));
  return `
    <article class="device-card">
      <div class="device-card__top">
        <div>
          <h2 class="device-card__title">${esc(tap.name)}</h2>
          <div class="device-card__meta num">ns=${tap.namespace};s=${esc(tap.tag)}</div>
        </div>
        <span class="state-pill">${tap.role.min_tap}..${tap.role.max_tap}</span>
      </div>
      <div class="tap-readout">
        <div>
          <div class="device-card__meta">Posisi tap</div>
          <div class="big-figure num">${cur}</div>
        </div>
        ${
          ratio
            ? `<div>
                <div class="device-card__meta">Tegangan rasio</div>
                <div class="big-figure num">${Number(ratio.value).toFixed(2)} ${esc(ratio.unit)}</div>
              </div>`
            : ""
        }
      </div>
      <div class="btn-row">
        <button type="button" class="btn btn--sm" data-write-sim="${tap.id}:${cur - 1}">Tap turun (-1)</button>
        <button type="button" class="btn btn--sm btn--primary" data-write-sim="${tap.id}:${cur + 1}">Tap naik (+1)</button>
        <button type="button" class="btn btn--sm" data-edit-point="${tap.id}">Edit</button>
      </div>
    </article>
  `;
}

function renderRelayCard(group, parts) {
  const oc = parts.over_current;
  const td = parts.time_delay;
  const en = parts.enabled;
  const trip = parts.trip_status;
  const curPt = oc?.role?.monitored_current_id != null ? pointById(oc.role.monitored_current_id) : null;
  const tripped = trip && Number(trip.value) !== 0;

  return `
    <article class="device-card">
      <div class="device-card__top">
        <div>
          <h2 class="device-card__title">Proteksi ${esc(group)}</h2>
          <div class="device-card__meta num">${oc ? `ns=${oc.namespace};s=${esc(oc.tag)}` : ""}</div>
        </div>
        <span class="state-pill" data-pos="${tripped ? "close" : "open"}">${
          tripped ? "TRIP AKTIF" : "NORMAL"
        }</span>
      </div>
      <div class="btn-row">
        ${
          oc
            ? `<label class="device-card__meta" for="oc-${oc.id}">Arus batas (A)</label>
               <input id="oc-${oc.id}" class="input input--inline num" type="number" step="any" data-inline-val="${oc.id}" value="${Number(oc.value)}">`
            : ""
        }
        ${
          td
            ? `<span class="device-card__meta num">Tunda ${Number(td.value)} s</span>`
            : ""
        }
        ${
          curPt
            ? `<span class="device-card__meta num">Arus ukur: ${Number(curPt.value).toFixed(1)} A</span>`
            : ""
        }
      </div>
      <div class="btn-row">
        ${
          en
            ? `<button type="button" class="btn btn--sm" data-set-val="${en.id}:${
                Number(en.value) !== 0 ? 0 : 1
              }">Enable: ${Number(en.value) !== 0 ? "Ya" : "Tidak"}</button>`
            : ""
        }
        ${
          trip
            ? `<button type="button" class="btn btn--sm ${tripped ? "btn--primary" : "btn--danger"}" data-set-val="${
                trip.id
              }:${tripped ? 0 : 1}">${tripped ? "Reset trip" : "Simulasi trip"}</button>`
            : ""
        }
      </div>
    </article>
  `;
}

function renderFieldRow(p) {
  const valText = p.data_type === "string" ? String(p.value) : Number(p.value);
  return `
    <tr>
      <td>
        <div><strong>${esc(p.name)}</strong></div>
        <div class="device-card__meta">${esc(p.folder)}</div>
      </td>
      <td class="num">
        <div>ns=${p.namespace};s=${esc(p.tag)}</div>
        ${p.ioa != null ? `<div class="device-card__meta">ns=${p.namespace};i=${p.ioa}</div>` : ""}
      </td>
      <td class="num">
        <div class="btn-row">
          <input class="input input--inline num" aria-label="Nilai ${esc(p.name)}" data-inline-val="${
            p.id
          }" value="${esc(valText)}">
          ${p.unit ? `<span>${esc(p.unit)}</span>` : ""}
        </div>
      </td>
      <td>
        <select class="select" aria-label="StatusCode ${esc(p.name)}" data-quality="${p.id}">
          ${QUALITIES.map(
            ([q, lbl]) => `<option value="${q}" ${p.quality === q ? "selected" : ""}>${lbl}</option>`
          ).join("")}
        </select>
      </td>
      <td>
        <div class="btn-row">
          ${
            p.role?.kind === "setpoint"
              ? `<button type="button" class="btn btn--sm btn--primary" data-write-prompt="${p.id}">Uji tulis</button>`
              : ""
          }
          <button type="button" class="btn btn--sm" data-edit-point="${p.id}">Edit</button>
        </div>
      </td>
    </tr>
  `;
}

function wireBayEvents(root, onSnap) {
  root.querySelectorAll("[data-folder]").forEach((el) => {
    el.onclick = () => {
      store.folderFilter = el.dataset.folder;
      renderBay(root, onSnap);
    };
  });

  const search = document.getElementById("bay-search");
  if (search) {
    search.oninput = () => {
      store.search = search.value;
      renderBay(root, onSnap);
      const again = document.getElementById("bay-search");
      if (again) {
        again.focus();
        again.setSelectionRange(again.value.length, again.value.length);
      }
    };
  }

  const resetBtn = document.getElementById("bay-reset-filter");
  if (resetBtn) {
    resetBtn.onclick = () => {
      store.folderFilter = "Semua";
      store.search = "";
      renderBay(root, onSnap);
    };
  }

  root.querySelectorAll("[data-set-val]").forEach((btn) => {
    btn.onclick = async () => {
      const [id, val] = btn.dataset.setVal.split(":");
      try {
        onSnap(await request(`/api/points/${id}/value`, { method: "POST", body: JSON.stringify({ value: Number(val) }) }));
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-write-sim]").forEach((btn) => {
    btn.onclick = async () => {
      const [id, val] = btn.dataset.writeSim.split(":");
      try {
        onSnap(await request(`/api/points/${id}/write-sim`, { method: "POST", body: JSON.stringify({ value: Number(val) }) }));
        toast("Perintah write dijalankan");
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-toggle-lr]").forEach((btn) => {
    btn.onclick = async () => {
      const id = Number(btn.dataset.toggleLr);
      const hasNode = btn.dataset.lrHasNode === "true";
      const pt = pointById(id);
      if (!pt) return;
      try {
        if (hasNode) {
          const next = Number(pt.value) !== 0 ? 0 : 1;
          onSnap(await request(`/api/points/${id}/value`, { method: "POST", body: JSON.stringify({ value: next }) }));
        } else {
          const updated = { ...pt, role: { ...pt.role, local: !pt.role.local } };
          onSnap(await request(`/api/points/${id}`, { method: "PUT", body: JSON.stringify(updated) }));
        }
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-inline-val]").forEach((inp) => {
    inp.onchange = async () => {
      const id = Number(inp.dataset.inlineVal);
      const pt = pointById(id);
      if (!pt) return;
      const val = pt.data_type === "string" ? inp.value : Number(inp.value);
      try {
        onSnap(await request(`/api/points/${id}/value`, { method: "POST", body: JSON.stringify({ value: val }) }));
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-quality]").forEach((sel) => {
    sel.onchange = async () => {
      const id = Number(sel.dataset.quality);
      try {
        onSnap(await request(`/api/points/${id}/quality`, { method: "POST", body: JSON.stringify({ quality: sel.value }) }));
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-write-prompt]").forEach((btn) => {
    btn.onclick = async () => {
      const id = Number(btn.dataset.writePrompt);
      const pt = pointById(id);
      if (!pt) return;
      const inp = root.querySelector(`[data-inline-val="${id}"]`);
      const val = inp ? Number(inp.value) : Number(pt.value);
      try {
        onSnap(await request(`/api/points/${id}/write-sim`, { method: "POST", body: JSON.stringify({ value: val }) }));
        toast("Setpoint ditulis melalui kontrol OPC UA");
      } catch (err) {
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-edit-point]").forEach((btn) => {
    btn.onclick = () => openPointDialog(pointById(Number(btn.dataset.editPoint)), onSnap);
  });
}

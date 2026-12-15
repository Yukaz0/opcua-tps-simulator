import { patchBayCards, renderBreakerCard, renderRelayCard, renderTapCard } from "./bay-cards.js";
import { wireBayEvents } from "./bay-events.js";
import { esc, isControlActive, store } from "./store.js";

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

function bayStructKey(points) {
  return JSON.stringify([
    store.folderFilter,
    store.search,
    points.map((p) => [
      p.id,
      p.folder,
      p.name,
      p.tag,
      p.namespace,
      p.ioa,
      p.data_type,
      p.unit,
      p.role?.kind,
      p.role?.feedback_id,
      p.role?.lr_id,
      p.role?.ratio_id,
      p.role?.travel_ms,
      p.role?.min_tap,
      p.role?.max_tap,
      p.role?.relay_group,
      p.role?.param,
      p.role?.monitored_current_id,
    ]),
  ]);
}

function patchBayLive(root, points, breakers, taps, relayGroups) {
  patchBayCards(root, breakers, taps, relayGroups);
  const byId = new Map(points.map((p) => [String(p.id), p]));
  root.querySelectorAll("[data-inline-val]").forEach((inp) => {
    if (document.activeElement === inp) return;
    const p = byId.get(inp.dataset.inlineVal);
    if (!p) return;
    const next = p.data_type === "string" ? String(p.value) : String(Number(p.value));
    if (inp.value !== next) inp.value = next;
  });
  root.querySelectorAll("[data-quality]").forEach((sel) => {
    if (document.activeElement === sel) return;
    const p = byId.get(sel.dataset.quality);
    if (p && sel.value !== p.quality) sel.value = p.quality;
  });
}

export function renderBay(root, onSnap, opts = {}) {
  const s = store.state;
  if (!s) return true;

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

  const key = bayStructKey(points);
  if (root.dataset.bayKey === key && root.querySelector("#switchgear-grid")) {
    patchBayLive(root, points, breakers, taps, relayGroups);
    return true;
  }

  if (opts.live && isControlActive(root)) {
    return false;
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

  root.dataset.bayKey = key;
  wireBayEvents(root, onSnap, () => renderBay(root, onSnap));
  return true;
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

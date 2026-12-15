import { esc, isLocalPoint, pointById } from "./store.js";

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

function findDataEl(root, selector, datasetKey, value) {
  for (const el of root.querySelectorAll(selector)) {
    if (el.dataset[datasetKey] === value) return el;
  }
  return null;
}

export function renderBreakerCard(cmd) {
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
        <span class="state-pill" data-breaker-pill="${cmd.id}" data-pos="${pos}">${esc(posLabel)}</span>
      </div>

      <div class="btn-row">
        ${
          fb
            ? `<button type="button" class="btn btn--sm" data-set-val="${fb.id}:1">Open</button>
               <button type="button" class="btn btn--sm" data-set-val="${fb.id}:2">Close</button>
               <button type="button" class="btn btn--sm" data-set-val="${fb.id}:0">Inter</button>`
            : ""
        }
        <button type="button" class="btn btn--sm btn--primary" data-breaker-test="${cmd.id}" data-write-sim="${cmd.id}:${
          pos === "open" ? 1 : 0
        }">${pos === "open" ? "Uji Close" : "Uji Open"}</button>
      </div>

      <div class="btn-row">
        <button type="button" class="btn btn--sm" data-breaker-lr="${cmd.id}" data-toggle-lr="${
          lr ? lr.id : cmd.id
        }" data-lr-has-node="${Boolean(lr)}">Mode: ${local ? "LOCAL (blokir)" : "REMOTE"}</button>
        <span class="device-card__meta num">Travel ${cmd.role.travel_ms || 0} ms</span>
        <button type="button" class="btn btn--sm" data-edit-point="${cmd.id}">Edit</button>
      </div>
    </article>
  `;
}

export function renderTapCard(tap) {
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
          <div class="big-figure num" data-tap-cur="${tap.id}">${cur}</div>
        </div>
        ${
          ratio
            ? `<div>
                <div class="device-card__meta">Tegangan rasio</div>
                <div class="big-figure num" data-tap-ratio="${tap.id}">${Number(ratio.value).toFixed(2)} ${esc(ratio.unit)}</div>
              </div>`
            : ""
        }
      </div>
      <div class="btn-row">
        <button type="button" class="btn btn--sm" data-tap-down="${tap.id}" data-write-sim="${tap.id}:${cur - 1}">Tap turun (-1)</button>
        <button type="button" class="btn btn--sm btn--primary" data-tap-up="${tap.id}" data-write-sim="${tap.id}:${cur + 1}">Tap naik (+1)</button>
        <button type="button" class="btn btn--sm" data-edit-point="${tap.id}">Edit</button>
      </div>
    </article>
  `;
}

export function renderRelayCard(group, parts) {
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
        <span class="state-pill" data-relay-pill="${esc(group)}" data-pos="${tripped ? "close" : "open"}">${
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
            ? `<span class="device-card__meta num" data-relay-td="${esc(group)}">Tunda ${Number(td.value)} s</span>`
            : ""
        }
        ${
          curPt
            ? `<span class="device-card__meta num" data-relay-cur="${esc(group)}">Arus ukur: ${Number(curPt.value).toFixed(1)} A</span>`
            : ""
        }
      </div>
      <div class="btn-row">
        ${
          en
            ? `<button type="button" class="btn btn--sm" data-relay-en="${esc(group)}" data-set-val="${en.id}:${
                Number(en.value) !== 0 ? 0 : 1
              }">Enable: ${Number(en.value) !== 0 ? "Ya" : "Tidak"}</button>`
            : ""
        }
        ${
          trip
            ? `<button type="button" class="btn btn--sm ${tripped ? "btn--primary" : "btn--danger"}" data-relay-trip="${esc(group)}" data-set-val="${
                trip.id
              }:${tripped ? 0 : 1}">${tripped ? "Reset trip" : "Simulasi trip"}</button>`
            : ""
        }
      </div>
    </article>
  `;
}

export function patchBayCards(root, breakers, taps, relayGroups) {
  for (const cmd of breakers) {
    const fb = cmd.role.feedback_id != null ? pointById(cmd.role.feedback_id) : null;
    const statusPt = fb || cmd;
    const [pos, posLabel] = posMeta(statusPt.value, statusPt.data_type === "boolean");
    const pill = root.querySelector(`[data-breaker-pill="${cmd.id}"]`);
    if (pill) {
      pill.dataset.pos = pos;
      pill.textContent = posLabel;
    }
    const testBtn = root.querySelector(`[data-breaker-test="${cmd.id}"]`);
    if (testBtn) {
      testBtn.dataset.writeSim = `${cmd.id}:${pos === "open" ? 1 : 0}`;
      testBtn.textContent = pos === "open" ? "Uji Close" : "Uji Open";
    }
    const lrBtn = root.querySelector(`[data-breaker-lr="${cmd.id}"]`);
    if (lrBtn) {
      lrBtn.textContent = `Mode: ${isLocalPoint(cmd) ? "LOCAL (blokir)" : "REMOTE"}`;
    }
  }

  for (const tap of taps) {
    const ratio = tap.role.ratio_id != null ? pointById(tap.role.ratio_id) : null;
    const cur = Math.round(Number(tap.value));
    const curEl = root.querySelector(`[data-tap-cur="${tap.id}"]`);
    if (curEl) curEl.textContent = String(cur);
    const ratioEl = root.querySelector(`[data-tap-ratio="${tap.id}"]`);
    if (ratioEl && ratio) ratioEl.textContent = `${Number(ratio.value).toFixed(2)} ${ratio.unit}`;
    const downBtn = root.querySelector(`[data-tap-down="${tap.id}"]`);
    if (downBtn) downBtn.dataset.writeSim = `${tap.id}:${cur - 1}`;
    const upBtn = root.querySelector(`[data-tap-up="${tap.id}"]`);
    if (upBtn) upBtn.dataset.writeSim = `${tap.id}:${cur + 1}`;
  }

  for (const [group, parts] of relayGroups.entries()) {
    const oc = parts.over_current;
    const td = parts.time_delay;
    const en = parts.enabled;
    const trip = parts.trip_status;
    const curPt = oc?.role?.monitored_current_id != null ? pointById(oc.role.monitored_current_id) : null;
    const tripped = Boolean(trip && Number(trip.value) !== 0);

    const pill = findDataEl(root, "[data-relay-pill]", "relayPill", group);
    if (pill) {
      pill.dataset.pos = tripped ? "close" : "open";
      pill.textContent = tripped ? "TRIP AKTIF" : "NORMAL";
    }
    const tdEl = findDataEl(root, "[data-relay-td]", "relayTd", group);
    if (tdEl && td) tdEl.textContent = `Tunda ${Number(td.value)} s`;
    const curEl = findDataEl(root, "[data-relay-cur]", "relayCur", group);
    if (curEl && curPt) curEl.textContent = `Arus ukur: ${Number(curPt.value).toFixed(1)} A`;
    const enBtn = findDataEl(root, "[data-relay-en]", "relayEn", group);
    if (enBtn && en) {
      const enabled = Number(en.value) !== 0;
      enBtn.dataset.setVal = `${en.id}:${enabled ? 0 : 1}`;
      enBtn.textContent = `Enable: ${enabled ? "Ya" : "Tidak"}`;
    }
    const tripBtn = findDataEl(root, "[data-relay-trip]", "relayTrip", group);
    if (tripBtn && trip) {
      tripBtn.className = `btn btn--sm ${tripped ? "btn--primary" : "btn--danger"}`;
      tripBtn.dataset.setVal = `${trip.id}:${tripped ? 0 : 1}`;
      tripBtn.textContent = tripped ? "Reset trip" : "Simulasi trip";
    }
  }
}

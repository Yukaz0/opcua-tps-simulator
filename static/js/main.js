import { connectEvents, request, toast } from "./api.js";
import { openPointDialog } from "./dialogs.js";
import { renderBay } from "./render-bay.js";
import { renderLog } from "./render-log.js";
import { renderSpace } from "./render-space.js";
import { renderTps } from "./render-tps.js";
import { isControlActive, routeFromHash, store } from "./store.js";

let pendingLiveRender = false;

function applySnapshot(snap) {
  store.state = snap;
  store.loading = false;
  store.netError = "";
  pendingLiveRender = false;
  renderAll(false);
}

function applyLiveSnapshot(snap) {
  store.state = snap;
  store.loading = false;
  store.netError = "";
  renderAll(true);
}

function renderAll(live = false) {
  const loadingEl = document.getElementById("loading-view");
  const errBanner = document.getElementById("error-banner");
  const errText = document.getElementById("error-text");

  if (loadingEl) loadingEl.hidden = !store.loading;
  const errMsg = store.netError || store.state?.error || "";
  if (errBanner && errText) {
    errBanner.hidden = !errMsg;
    if (errMsg) errText.textContent = errMsg;
  }

  const s = store.state;
  const epEl = document.getElementById("endpoint-text");
  if (epEl && s) {
    const host = s.settings.bind_ip === "0.0.0.0" ? location.hostname || "127.0.0.1" : s.settings.bind_ip;
    epEl.textContent = `opc.tcp://${host}:${s.bound_port}`;
  }

  const chip = document.getElementById("conn-chip");
  if (chip && s) {
    if (!s.running) {
      chip.dataset.state = "error";
      chip.textContent = "Server berhenti";
    } else if (s.sessions_active > 0) {
      chip.dataset.state = "online";
      chip.textContent = `${s.sessions_active} sesi aktif`;
    } else {
      chip.dataset.state = "wait";
      chip.textContent = "Menunggu klien";
    }
  }

  document.querySelectorAll(".nav-tab").forEach((a) => {
    if (a.dataset.route === store.route) {
      a.setAttribute("aria-current", "page");
    } else {
      a.removeAttribute("aria-current");
    }
  });

  const views = {
    bay: document.getElementById("view-bay"),
    space: document.getElementById("view-space"),
    tps: document.getElementById("view-tps"),
    log: document.getElementById("view-log"),
  };

  for (const [key, el] of Object.entries(views)) {
    if (el) el.hidden = store.loading || key !== store.route;
  }
  if (store.loading || !s) return;

  if (store.route === "bay" && views.bay) {
    if (renderBay(views.bay, applySnapshot, { live }) === false) {
      pendingLiveRender = true;
    } else {
      pendingLiveRender = false;
    }
    return;
  }

  const activeView = views[store.route];
  if (live && isControlActive(activeView)) {
    pendingLiveRender = true;
    return;
  }
  pendingLiveRender = false;
  if (store.route === "space" && views.space) renderSpace(views.space, applySnapshot);
  if (store.route === "tps" && views.tps) renderTps(views.tps, applySnapshot);
  if (store.route === "log" && views.log) renderLog(views.log, applySnapshot);
}

async function loadInitial() {
  try {
    const snap = await request("/api/state");
    applySnapshot(snap);
  } catch (err) {
    store.loading = false;
    store.netError = err.message;
    renderAll();
  }
}

function initTheme() {
  const btn = document.getElementById("theme-btn");
  if (!btn) return;
  btn.onclick = () => {
    const cur = document.documentElement.dataset.mode;
    const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
    const next = cur ? (cur === "dark" ? "light" : "dark") : prefersDark ? "light" : "dark";
    document.documentElement.dataset.mode = next;
    localStorage.setItem("opcua-sim-theme", next);
  };
}

function init() {
  store.route = routeFromHash();
  window.addEventListener("hashchange", () => {
    store.route = routeFromHash();
    renderAll();
  });

  initTheme();

  document.getElementById("add-point-btn").onclick = () => {
    openPointDialog(null, applySnapshot);
  };

  document.getElementById("copy-endpoint").onclick = async () => {
    const text = document.getElementById("endpoint-text")?.textContent || "";
    try {
      await navigator.clipboard.writeText(text);
      toast(`Disalin: ${text}`);
    } catch {
      toast(text);
    }
  };

  document.getElementById("retry-btn").onclick = () => {
    store.loading = true;
    renderAll();
    loadInitial();
  };

  const mainEl = document.getElementById("app-main");
  const flushPending = () => {
    const activeView = document.getElementById(`view-${store.route}`);
    if (pendingLiveRender && !isControlActive(activeView)) {
      pendingLiveRender = false;
      renderAll(true);
    }
  };
  if (mainEl) {
    mainEl.addEventListener("pointerdown", (ev) => {
      const ctrl = ev.target.closest("input, select, textarea");
      store.pointerControl = ctrl;
    });
    window.addEventListener("pointerup", () => {
      store.pointerControl = null;
      queueMicrotask(flushPending);
    });
    window.addEventListener("pointercancel", () => {
      store.pointerControl = null;
      queueMicrotask(flushPending);
    });
    mainEl.addEventListener("focusout", () => {
      queueMicrotask(flushPending);
    });
  }

  renderAll();
  loadInitial();
  connectEvents(applyLiveSnapshot, (msg) => {
    store.netError = msg;
    renderAll();
  });
}

document.addEventListener("DOMContentLoaded", init);

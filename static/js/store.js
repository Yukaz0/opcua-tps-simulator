export const store = {
  state: null,
  route: "bay",
  loading: true,
  netError: "",
  folderFilter: "Semua",
  search: "",
  selectedPointId: null,
  logCategory: "Semua",
  tracePaused: false,
  pointerControl: null,
};

export function isControlActive(container) {
  if (!container) return false;
  const isCtrl = (el) =>
    el && (el.tagName === "INPUT" || el.tagName === "SELECT" || el.tagName === "TEXTAREA") && container.contains(el);
  return isCtrl(document.activeElement) || isCtrl(store.pointerControl);
}

export function routeFromHash() {
  const raw = (location.hash || "#bay").replace(/^#/, "");
  if (["bay", "space", "tps", "log"].includes(raw)) return raw;
  return "bay";
}

export function esc(str) {
  return String(str ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

export function formatTime(ms) {
  if (!ms) return "-";
  const d = new Date(ms);
  return d.toLocaleTimeString("id-ID", { hour12: false });
}

export function pointById(id) {
  if (!store.state || id == null) return null;
  return store.state.points.find((p) => p.id === id) || null;
}

export function isLocalPoint(point) {
  if (!point || !point.role) return false;
  if (point.role.lr_id != null) {
    const lr = pointById(point.role.lr_id);
    if (lr) {
      const remote = Number(lr.value) !== 0;
      const invert = Boolean(lr.role && lr.role.invert);
      return invert ? remote : !remote;
    }
  }
  return Boolean(point.role.local);
}

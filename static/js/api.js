export async function request(url, options = {}) {
  const init = {
    headers: { "Content-Type": "application/json" },
    ...options,
  };
  const res = await fetch(url, init);
  if (!res.ok) {
    let msg = `HTTP ${res.status}`;
    try {
      const data = await res.json();
      if (data && data.error) msg = data.error;
    } catch {
      // ignore non-json error body
    }
    throw new Error(msg);
  }
  const ct = res.headers.get("content-type") || "";
  if (ct.includes("application/json")) return res.json();
  return res.text();
}

export function toast(message, isError = false) {
  const el = document.getElementById("toast");
  if (!el) return;
  el.textContent = message;
  el.dataset.error = isError ? "true" : "false";
  el.hidden = false;
  clearTimeout(el._timer);
  el._timer = setTimeout(() => {
    el.hidden = true;
  }, 3200);
}

export function connectEvents(onSnapshot, onError) {
  const es = new EventSource("/api/events");
  es.onmessage = (ev) => {
    try {
      onSnapshot(JSON.parse(ev.data));
    } catch {
      // ignore malformed event
    }
  };
  es.onerror = () => {
    onError("Koneksi live terputus, mencoba menyambung ulang…");
  };
  return es;
}

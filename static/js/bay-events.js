import { request, toast } from "./api.js";
import { openPointDialog } from "./dialogs.js";
import { pointById, store } from "./store.js";

export function wireBayEvents(root, onSnap, rerender) {
  root.querySelectorAll("[data-folder]").forEach((el) => {
    el.onclick = () => {
      store.folderFilter = el.dataset.folder;
      rerender();
    };
  });

  const search = document.getElementById("bay-search");
  if (search) {
    search.oninput = () => {
      store.search = search.value;
      rerender();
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
      rerender();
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
        inp.value = pt.data_type === "string" ? String(pt.value) : String(Number(pt.value));
        toast(err.message, true);
      }
    };
  });

  root.querySelectorAll("[data-quality]").forEach((sel) => {
    sel.onchange = async () => {
      const id = Number(sel.dataset.quality);
      const pt = pointById(id);
      try {
        onSnap(await request(`/api/points/${id}/quality`, { method: "POST", body: JSON.stringify({ quality: sel.value }) }));
      } catch (err) {
        if (pt) sel.value = pt.quality;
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

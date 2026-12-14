import { request, toast } from "./api.js";
import { openPointDialog } from "./dialogs.js";
import { esc, pointById, store } from "./store.js";

export function renderSpace(root, onSnap) {
  const s = store.state;
  if (!s) return;
  const points = s.points || [];
  const folders = s.folders || [];
  const grouped = new Map();
  for (const f of folders) grouped.set(f, []);
  for (const p of points) {
    if (!grouped.has(p.folder)) grouped.set(p.folder, []);
    grouped.get(p.folder).push(p);
  }

  if (store.selectedPointId == null && points.length > 0) {
    store.selectedPointId = points[0].id;
  }
  const selected = pointById(store.selectedPointId);

  root.innerHTML = `
    <div class="section-head">
      <div>
        <h1>Address space OPC UA</h1>
        <p class="section-sub">Hierarki node Objects (ns=0;i=85), inspeksi atribut, dan uji Write langsung.</p>
      </div>
      <form id="folder-form" class="btn-row">
        <label class="visually-hidden" for="new-folder-name">Nama folder baru</label>
        <input id="new-folder-name" class="input" placeholder="Nama folder baru" required>
        <button type="submit" class="btn">Tambah folder</button>
      </form>
    </div>

    <div class="split-view">
      <div class="panel">
        <h2>Pohon node (ns=2)</h2>
        ${
          grouped.size === 0
            ? `<div class="empty-state">
                <p>Address space belum memiliki folder.</p>
                <button type="button" class="btn btn--primary" id="space-add-btn">Tambah node pertama</button>
              </div>`
            : `<ul class="tree-list" role="tree">
                ${Array.from(grouped.entries())
                  .map(
                    ([folder, items]) => `
                    <li>
                      <div class="tree-folder">
                        <span>Folder/${esc(folder)}</span>
                        <span class="device-card__meta num">${items.length} node</span>
                      </div>
                      <ul class="tree-list">
                        ${items
                          .map(
                            (p) => `
                            <li>
                              <button type="button" class="tree-item" data-pick-node="${p.id}" aria-selected="${
                                selected?.id === p.id
                              }">
                                <span>${esc(p.tag)}</span>
                                <span class="device-card__meta num">${p.ioa != null ? `i=${p.ioa}` : p.data_type}</span>
                              </button>
                            </li>`
                          )
                          .join("")}
                      </ul>
                    </li>`
                  )
                  .join("")}
                ${
                  s.tps?.bulk_active > 0
                    ? `<li>
                        <div class="tree-folder">
                          <span>Folder/TPS_Bulk</span>
                          <span class="device-card__meta num">${s.tps.bulk_active} node Double</span>
                        </div>
                      </li>`
                    : ""
                }
              </ul>`
        }
      </div>

      <div class="panel">
        ${
          selected
            ? `
              <div class="device-card__top">
                <div>
                  <h2>${esc(selected.name)}</h2>
                  <div class="device-card__meta num">ns=${selected.namespace};s=${esc(selected.tag)}</div>
                </div>
                <div class="btn-row">
                  <button type="button" class="btn btn--sm" id="space-edit-node">Edit</button>
                  <button type="button" class="btn btn--sm btn--danger" id="space-del-node">Hapus</button>
                </div>
              </div>

              <dl class="attr-dl">
                <dt>NodeId string</dt><dd class="num">ns=${selected.namespace};s=${esc(selected.tag)}</dd>
                <dt>NodeId numerik</dt><dd class="num">${
                  selected.ioa != null ? `ns=${selected.namespace};i=${selected.ioa}` : "Tidak diset"
                }</dd>
                <dt>Folder</dt><dd>${esc(selected.folder)}</dd>
                <dt>DataType</dt><dd class="num">${esc(selected.data_type)}</dd>
                <dt>AccessLevel</dt><dd>${selected.access === "read_write" ? "CurrentRead | CurrentWrite" : "CurrentRead"}</dd>
                <dt>StatusCode</dt><dd class="num">${esc(selected.quality)}</dd>
                <dt>Peran</dt><dd class="num">${esc(selected.role?.kind || "telemetry")}</dd>
                <dt>Nilai saat ini</dt><dd class="num"><strong>${esc(selected.value)}</strong> ${esc(selected.unit)}</dd>
              </dl>

              <form id="space-write-form" class="btn-row">
                <label class="visually-hidden" for="space-write-val">Nilai uji tulis</label>
                <input id="space-write-val" class="input num" value="${esc(selected.value)}">
                <button type="submit" class="btn btn--primary">Simulasi OPC UA Write</button>
              </form>
            `
            : `<div class="empty-state">
                <p>Pilih salah satu node dari pohon di sebelah kiri untuk melihat atribut OPC UA.</p>
              </div>`
        }
      </div>
    </div>
  `;

  root.querySelectorAll("[data-pick-node]").forEach((btn) => {
    btn.onclick = () => {
      store.selectedPointId = Number(btn.dataset.pickNode);
      renderSpace(root, onSnap);
    };
  });

  const folderForm = document.getElementById("folder-form");
  if (folderForm) {
    folderForm.onsubmit = async (ev) => {
      ev.preventDefault();
      const inp = document.getElementById("new-folder-name");
      try {
        onSnap(await request("/api/folders", { method: "POST", body: JSON.stringify({ name: inp.value }) }));
        inp.value = "";
        toast("Folder ditambahkan");
      } catch (err) {
        toast(err.message, true);
      }
    };
  }

  const addBtn = document.getElementById("space-add-btn");
  if (addBtn) addBtn.onclick = () => openPointDialog(null, onSnap);

  const editBtn = document.getElementById("space-edit-node");
  if (editBtn && selected) editBtn.onclick = () => openPointDialog(selected, onSnap);

  const delBtn = document.getElementById("space-del-node");
  if (delBtn && selected) {
    delBtn.onclick = async () => {
      if (!confirm(`Hapus node ${selected.tag}?`)) return;
      try {
        store.selectedPointId = null;
        onSnap(await request(`/api/points/${selected.id}`, { method: "DELETE" }));
        toast("Node dihapus");
      } catch (err) {
        toast(err.message, true);
      }
    };
  }

  const writeForm = document.getElementById("space-write-form");
  if (writeForm && selected) {
    writeForm.onsubmit = async (ev) => {
      ev.preventDefault();
      const raw = document.getElementById("space-write-val").value;
      const val = selected.data_type === "string" ? raw : Number(raw);
      try {
        onSnap(
          await request(`/api/points/${selected.id}/write-sim`, {
            method: "POST",
            body: JSON.stringify({ value: val }),
          })
        );
        toast("Write berhasil");
      } catch (err) {
        toast(err.message, true);
      }
    };
  }
}

# Simulator RTU & TPS OPC UA (Rust)

Simulator server OPC UA gardu induk dan pembangkit beban TPS berbasis Rust dengan Web UI tertanam. Kompatibel dengan FEP OPC UA serta klien OPC UA standar (UaExpert, `asyncua`).

## Fitur Utama

- **Address Space Hierarkis**: Folder `Bay_Incoming`, `Feeder_1`, `Trafo_1`, `Proteksi`, `Pengukuran`, dan `TPS_Bulk` di bawah `Objects (ns=0;i=85)`.
- **Dual NodeId**: Setiap point mendukung pengalamatan numerik (`ns=2;i=<ioa>`) untuk langganan FEP dan string (`ns=2;s=<tag>`) untuk perintah perangkat.
- **Perangkat Gardu Induk**:
  - Circuit Breaker / LBS dengan `travel_ms` (melewati posisi intermediate `0` sebelum `1` Open atau `2` Close) serta interlock Local/Remote (`BadUserAccessDenied`).
  - Transformer Tap Changer (`TR1.TapPosition` menghitung ulang `TR1.VoltageRatio`).
  - Protection Relay (`REL_F1.OverCurrentSetting`, `TimeSetting`, `EnableSetting`, `Trip`) dengan auto-trip saat arus melebihi ambang batas.
  - Setpoint Analog dengan feedback otomatis, Quality `StatusCode` per node, dan simulasi gelombang (`Random`, `Sine`, `Ramp`, `Toggle`, `Counter`).
- **Generator Beban TPS**:
  - Mode bulk node pada server utama (`0..=20000` node) dan pool virtual RTU multi-port (`port_base .. port_base + N - 1`).
  - Preset cepat, pemicu burst instan, serta grafik live 60 detik untuk `dibangkitkan/dtk` vs `terkirim/dtk`, `Publish/dtk`, CPU%, dan RSS MB.
- **Keamanan & Integrasi**:
  - `SecurityPolicy#None` dan `Basic256Sha256` (`Sign` & `SignAndEncrypt`) dengan generator sertifikat RSA-2048 otomatis.
  - Autentikasi `Anonymous` dan `Username / Password`.
  - Ekspor/Impor konfigurasi JSON, Template JSON, serta ekspor **Seed SQL PostgreSQL** untuk FEP OPC UA.

## Menjalankan

```bash
cargo run --release -- --http 0.0.0.0:8080 --opcua-port 4840
```

Buka `http://localhost:8080`.

| Argumen | Default | Keterangan |
|---|---|---|
| `--http` | `0.0.0.0:8080` | Alamat web UI |
| `--opcua-port` | `4840` (dari config) | Mengunci port OPC UA |
| `--data` | `simulator-opcua.json` | Penyimpanan state lokal |
| `--seed` | opsional | File JSON awal jika `--data` belum ada |

### Docker

```bash
docker compose up -d --build
```

Web UI tersedia di `http://localhost:6767` (bisa diubah lewat `HTTP_PORT`) dan OPC UA di `opc.tcp://localhost:4840`.

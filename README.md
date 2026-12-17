# Kawanan

Studio, operator, dan viewer pertunjukan drone dalam satu aplikasi. Mesin dan server ditulis dalam Rust, antarmukanya React (`.tsx`) yang ditanam ke dalam satu berkas program.

## Menjalankan

Buka `dist/Kawanan.app`. Untuk membangunnya sendiri (perlu Rust, Node.js, dan Xcode Command Line Tools):

```bash
packaging/macos.sh
```

Opsi baris perintah:

| Opsi | Kegunaan |
| --- | --- |
| `--headless` | tanpa jendela, dibuka lewat peramban |
| `--lan` | perangkat lain di jaringan bisa menonton, tetapi tidak bisa memerintah |
| `--port 7788` | port server |
| `--data folder` | tempat proyek dan musik (bawaan `~/Library/Application Support/Kawanan`) |

## Studio

1. Tambahkan babak: bola, cincin, cakram, kisi, kubus, pusaran, hati, bintang, ombak, teks, atau gambar.
2. Atur ukuran, gerakan, dan efek cahaya. Lepas landas, transisi, pulang, dan mendarat dibuat otomatis.
3. Pilih musik dan deteksi temponya supaya formasi terbentuk tepat pada ketukan.
4. Periksa tab Keselamatan: jarak antar drone, ketinggian, kecepatan, percepatan, geofence, dan lama terbang.
5. Klik "Muat ke Operator", atau ekspor ke Skybrush `.skyc` / CSV. Berkas `.skyc` juga bisa dibuka.

## Operator

Tujuh tahap harus hijau sebelum peluncuran: pertunjukan, lokasi, armada, kirim data, pemeriksaan onboard, pemeriksaan lapangan, dan otorisasi. Pertunjukan yang melanggar batas aman tidak bisa diluncurkan.

| Perintah | Akibat |
| --- | --- |
| Tahan | armada melambat lalu melayang |
| Pulang aman | kembali ke landasan lewat jalur baru yang bebas tabrakan |
| Turun di tempat | mendarat tegak lurus, semua atau drone terpilih |
| Matikan motor | drone jatuh; tombol harus ditahan 2 detik |

Armada simulasi aktif sejak awal. "Latihan gangguan" menirukan jamming, spoofing, tautan putus, baterai lemah, dan motor gagal.

## Memakai drone asli

**Dukungan MAVLink baru diuji dengan autopilot tiruan dan dicocokkan dengan kode sumber ArduPilot dan PX4. Belum pernah diuji di SITL maupun drone sungguhan.** Urutan yang disarankan: SITL, satu drone tanpa baling-baling, satu drone terbang, lalu beberapa drone.

- Arahkan keluaran MAVLink UDP setiap drone ke port 14550 komputer ini. Setiap drone perlu `SYSID` berbeda (maksimal sekitar 250).
- Posisi dikirim 10 kali per detik selama terbang, jadi jaringan radio harus andal. Pertunjukan tidak disimpan di dalam drone.
- ArduPilot: atur `NTF_LED_OVERRIDE=1` agar lampu menurut. Atur `FS_GCS_ENABLE`; nilai bawaan 0 membuat drone terus melayang bila tautan putus.
- PX4: perintah lampu MAVLink tidak dikenal, jadi warnanya perlu pengendali lampu terpisah. Atur tindakan saat OFFBOARD hilang.
- Geofence aplikasi tidak dikirim ke drone. Pasang juga geofence di autopilot.
- Izin terbang, NOTAM, dan pilot keselamatan tetap tanggung jawab penyelenggara.

## Pengembangan

```bash
cargo test --no-default-features
```

| Folder | Isi |
| --- | --- |
| `src/choreo` | formasi, pemasangan drone, transisi, cahaya, validasi |
| `src/live` | mesin operator, simulator, MAVLink |
| `src/server.rs`, `src/window.rs` | server lokal dan jendela |
| `ui/src` | antarmuka React |

## Lisensi referensi

Kode di folder ini ditulis dari awal. Skybrush (GPLv3) dan mavsdk_drone_show (PolyForm Noncommercial) hanya menjadi acuan format dan alur kerja, kodenya tidak disalin.

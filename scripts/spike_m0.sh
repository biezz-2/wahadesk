#!/usr/bin/env bash
set -euo pipefail

echo "=== WahaDesk Gate G0 — Spike M0 Harness (S1–S4) ==="

echo
echo "[S3 & Core/Storage/Client Automated Tests]"
cargo test -p wahadesk-core -p wahadesk-storage -p wahadesk-waha-client -j 4

echo
echo "[S1 UI Check]"
cargo check -p wahadesk-app --examples -j 4
echo "-> Untuk menjalankan uji interaktif 10.000 pesan & frame p95:"
echo "   cargo run -p wahadesk-app --example spike_s1_chat_ui"

echo
echo "[S2 WAHA Local & Docker Check]"
if command -v docker >/dev/null 2>&1; then
  docker ps --filter "name=wahadesk-local-waha" --format "table {{.Names}}\t{{.Status}}\t{{.Ports}}" || true
  if docker ps --filter "name=wahadesk-local-waha" --format "{{.Names}}" | grep -q wahadesk-local-waha; then
    docker stats --no-stream wahadesk-local-waha
  else
    echo "-> Container wahadesk-local-waha belum berjalan. Jalankan: cd deploy/local && docker compose up -d"
  fi
else
  echo "-> Docker tidak ditemukan di host ini."
fi

echo
echo "[S4 Linux Secret Service / Keyring Check]"
if [ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]; then
  echo "-> DBUS_SESSION_BUS_ADDRESS terdeteksi: ${DBUS_SESSION_BUS_ADDRESS}"
else
  echo "-> DBUS_SESSION_BUS_ADDRESS tidak aktif (mode headless/SSH); WahaDesk akan fail-closed sesuai FR-003."
fi

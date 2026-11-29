# Copyright (c) 2026 Ednelson dos santos
# SPDX-License-Identifier: MPL-2.0
"""Servidor de teste do socket broker no Lumia (S1 sem TLS, S2 com TLS).

    python experiments/socket-broker/server.py [--port 5299] [--tls-port 5298] [--every 60]

- porta 5299: TCP puro (S1);
- porta 5298: TLS com certs/server.crt (CA de teste em certs/ca.crt; gere
  com certs, veja o README).

Para cada cliente, mostra o que o Lumia manda e, a cada `--every` segundos,
manda uma linha "Mensagem N do PC (HH:MM:SS)". Cada linha deve acordar o app
no Lumia, mesmo pausado ou fechado. Para mandar uma linha na hora, crie o
arquivo experiments/socket-broker/enviar.txt com o texto (vai para todos).
"""
import argparse
import socket
import ssl
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
TRIGGER = HERE / "enviar.txt"
CLIENTS = []
LOCK = threading.Lock()


def now():
    return time.strftime("%H:%M:%S")


def log(text):
    print(f"[{now()}] {text}", flush=True)


def serve_client(conn, label, every):
    log(f"{label}: conectou")
    with LOCK:
        CLIENTS.append(conn)
    conn.settimeout(1.0)
    n = 0
    last = time.time()
    try:
        while True:
            try:
                data = conn.recv(4096)
                if not data:
                    log(f"{label}: fechou")
                    return
                log(f"{label}: do Lumia: {data.decode('utf-8', 'replace').strip()}")
            except (socket.timeout, TimeoutError):
                pass
            except ssl.SSLWantReadError:
                pass
            text = None
            if TRIGGER.exists():
                with LOCK:
                    if TRIGGER.exists():
                        text = TRIGGER.read_text(encoding="utf-8").strip() or "teste"
                        TRIGGER.unlink()
            elif time.time() - last >= every:
                n += 1
                text = f"Mensagem {n} do PC ({now()})"
            if text:
                last = time.time()
                conn.sendall((text + "\n").encode("utf-8"))
                log(f"{label}: enviado: {text}")
    except (OSError, ssl.SSLError) as e:
        log(f"{label}: caiu: {e}")
    finally:
        with LOCK:
            if conn in CLIENTS:
                CLIENTS.remove(conn)
        conn.close()


def listen(port, every, tls_context=None):
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("0.0.0.0", port))
    srv.listen()
    kind = "TLS" if tls_context else "TCP"
    log(f"esperando o Lumia na porta {port} ({kind}, uma linha a cada {every} s)")
    while True:
        conn, addr = srv.accept()
        label = f"{kind} {addr[0]}:{addr[1]}"
        if tls_context:
            try:
                conn.settimeout(15)
                conn = tls_context.wrap_socket(conn, server_side=True)
                log(f"{label}: TLS ok ({conn.version()}, {conn.cipher()[0]})")
            except (OSError, ssl.SSLError) as e:
                log(f"{label}: TLS falhou: {e}")
                conn.close()
                continue
        threading.Thread(target=serve_client, args=(conn, label, every), daemon=True).start()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=5299)
    parser.add_argument("--tls-port", type=int, default=5298)
    parser.add_argument("--every", type=int, default=60)
    args = parser.parse_args()

    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_2  # o Windows 10 Mobile 1703 vai até o TLS 1.2
    context.load_cert_chain(HERE / "certs" / "server.crt", HERE / "certs" / "server.key")

    threading.Thread(target=listen, args=(args.tls_port, args.every, context), daemon=True).start()
    listen(args.port, args.every)


if __name__ == "__main__":
    main()

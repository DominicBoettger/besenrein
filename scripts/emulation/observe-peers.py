"""Observe loopback IPC direction without sending frames or recording payloads."""
import selectors
import socket
import time

selector = selectors.DefaultSelector()
for port in (12108, 12127, 12128):
    listener = socket.socket()
    listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    listener.bind(("127.0.0.1", port))
    listener.listen(4)
    listener.setblocking(False)
    selector.register(listener, selectors.EVENT_READ, ("listener", port))

reported = set()


def connected(conn, port):
    conn.setblocking(False)
    selector.register(conn, selectors.EVENT_READ, ("stream", port))
    if (port, "connected") not in reported:
        reported.add((port, "connected"))
        print(f"peer {port}: connected", flush=True)


manager_client = None
retry = 0
print("ready", flush=True)
while True:
    if manager_client is None and time.monotonic() >= retry:
        retry = time.monotonic() + 0.25
        try:
            manager_client = socket.create_connection(("127.0.0.1", 12109), timeout=0.2)
        except (ConnectionRefusedError, TimeoutError):
            pass
        else:
            connected(manager_client, 12109)
    for key, _ in selector.select(timeout=0.25):
        role, port = key.data
        if role == "listener":
            conn, _ = key.fileobj.accept()
            if len(selector.get_map()) >= 20:
                conn.close()
            else:
                connected(conn, port)
        else:
            try:
                data = key.fileobj.recv(4096)
            except ConnectionResetError:
                data = b""
            if data and (port, "data") not in reported:
                reported.add((port, "data"))
                print(f"peer {port}: guest sent data before any mock message", flush=True)
                if port == 12127:
                    # The real client opens with a 31 byte type request and waits for a reply. An echo with zero
                    # fields is accepted ("get type success"), which lets its start-up continue.
                    key.fileobj.sendall(data)
                    print("peer 12127: echoed the type request", flush=True)
            if not data:
                selector.unregister(key.fileobj)
                key.fileobj.close()
                if key.fileobj is manager_client:
                    manager_client = None

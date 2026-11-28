"""Exercise the generated guest trust store against a disposable loopback TLS endpoint."""
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

root = Path(sys.argv[1])
ca = root / "etc/ssl/valetudo"
with tempfile.TemporaryDirectory() as scratch:
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=scratch, check=True, stderr=subprocess.DEVNULL)
    openssl("req","-new","-newkey","ec","-pkeyopt","ec_paramgen_curve:P-256","-nodes",
            "-subj","/CN=localhost","-keyout","leaf.key","-out","request")
    (Path(scratch)/"ext").write_text("subjectAltName=DNS:localhost\n")
    openssl("x509","-req","-in","request","-CA",ca/"ca.pem","-CAkey",ca/"ca.key",
            "-set_serial","2","-days","1","-extfile","ext","-out","leaf.pem")
    openssl("req","-x509","-newkey","ec","-pkeyopt","ec_paramgen_curve:P-256","-nodes",
            "-subj","/CN=Other synthetic CA","-days","1","-keyout","other.key","-out","other.pem")
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.load_cert_chain(Path(scratch)/"leaf.pem", Path(scratch)/"leaf.key")
    with socket.socket() as listener:
        listener.bind(("127.0.0.1",0))
        listener.listen()
        listener.settimeout(3)
        def serve():
            for _ in range(2):
                conn, _ = listener.accept()
                with conn:
                    conn.settimeout(3)
                    try:
                        with server.wrap_socket(conn, server_side=True) as s:
                            s.sendall(b"1")
                    except ssl.SSLError:
                        pass
        worker = threading.Thread(target=serve)
        worker.start()
        for trusted in (True,False):
            client = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
            client.load_verify_locations(root/"etc/ssl/cacert.pem" if trusted else Path(scratch)/"other.pem")
            with socket.create_connection(listener.getsockname(),timeout=3) as sock:
                try:
                    with client.wrap_socket(sock,server_hostname="localhost") as s:
                        assert trusted and s.recv(1)==b"1"
                except ssl.SSLCertVerificationError:
                    if trusted:
                        raise
        worker.join()
print("Loopback TLS: trusted CA accepted, untrusted issuer rejected")

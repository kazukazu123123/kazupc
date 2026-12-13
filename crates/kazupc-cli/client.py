#!/usr/bin/env python3
"""Example kazupc-cli client.

Connects to a kazupc-cli server, prints HELLO/STATUS, saves the
latest frame of each display as a PPM file, appends audio to a
WAV file, and forwards simple commands typed on stdin:

    key CODE DOWN        HID usage code, DOWN 0/1 (Enter=40, Esc=41,
                         F2=59, F12=69, arrows 79-82, Shift=225)
    mouse X Y [DISPLAY]  absolute pointer position in guest pixels
    button BIT DOWN      BIT 0=left 1=right
    wheel DELTA
    motion DX DY         relative motion (guest relative mode)
    capture 0/1
    reset
    speed IPS            per-hart limit, 0 = unlimited
    run 0/1              pause / resume
    frame [DISPLAY]      request a fresh frame
    ping [TEXT]
    quit

Usage: client.py [host] [port] [--frame out.ppm] [--wav out.wav]
"""

import socket
import struct
import sys
import threading
import wave

# Server -> client
MSG_HELLO, MSG_FRAME, MSG_AUDIO, MSG_STATUS, MSG_ERROR, MSG_PONG = 1, 2, 3, 4, 5, 6
# Client -> server
MSG_KEY, MSG_MOUSE_POS, MSG_MOUSE_BUTTON, MSG_MOUSE_WHEEL = 0x81, 0x82, 0x83, 0x84
MSG_MOUSE_MOTION, MSG_MOUSE_CAPTURE, MSG_RESET, MSG_SPEED = 0x85, 0x86, 0x87, 0x88
MSG_RUN, MSG_PING, MSG_REQUEST_FRAME = 0x89, 0x8A, 0x8B


def send(sock, msg_type, payload=b""):
    sock.sendall(struct.pack("<BI", msg_type, len(payload)) + payload)


def recv_exact(sock, n):
    data = b""
    while len(data) < n:
        chunk = sock.recv(n - len(data))
        if not chunk:
            raise ConnectionError("server closed the connection")
        data += chunk
    return data


class Client:
    def __init__(self, sock, frame_path, wav_path):
        self.sock = sock
        self.frame_path = frame_path
        self.frames = {}  # display_id -> [width, height, bytearray BGRA]
        self.wav = None
        if wav_path:
            self.wav = wave.open(wav_path, "wb")
            self.wav.setnchannels(2)
            self.wav.setsampwidth(2)
            self.wav.setframerate(48000)

    def run(self):
        while True:
            msg_type, length = struct.unpack("<BI", recv_exact(self.sock, 5))
            payload = recv_exact(self.sock, length) if length else b""
            handler = {
                MSG_HELLO: self.on_hello,
                MSG_FRAME: self.on_frame,
                MSG_AUDIO: self.on_audio,
                MSG_STATUS: self.on_status,
                MSG_ERROR: lambda p: print("error:", p.decode(errors="replace")),
                MSG_PONG: lambda p: print("pong:", p.decode(errors="replace")),
            }.get(msg_type)
            if handler:
                handler(payload)
            else:
                print(f"unknown message {msg_type:#04x} ({length} bytes)")

    def on_hello(self, p):
        version, displays, _reserved = struct.unpack_from("<HBB", p, 0)
        rate, channels, bits = struct.unpack_from("<IBB", p, 4)
        print(f"hello: protocol v{version}, audio {rate} Hz {channels}ch {bits}bit")
        at = 10
        for _ in range(displays):
            display_id, width, height, refresh = struct.unpack_from("<IIII", p, at)
            at += 16
            print(f"  display {display_id}: {width}x{height}@{refresh}")

    def on_frame(self, p):
        display_id, generation, width, height = struct.unpack_from("<IQII", p, 0)
        pixel_format, encoding = p[20], p[21]
        assert pixel_format == 0, f"unknown pixel format {pixel_format}"
        row = width * 4
        if encoding == 0:  # full frame
            pixels = bytearray(p[22:22 + row * height])
        elif encoding == 1:  # changed rows against the previous frame
            pixels = self.frames[display_id][2]
            (count,) = struct.unpack_from("<I", p, 22)
            at = 26
            for _ in range(count):
                (y,) = struct.unpack_from("<I", p, at)
                at += 4
                pixels[y * row:(y + 1) * row] = p[at:at + row]
                at += row
        else:
            raise ValueError(f"unknown frame encoding {encoding}")
        self.frames[display_id] = [width, height, pixels]
        if self.frame_path:
            path = self.frame_path
            if display_id:
                path = f"{path}.{display_id}"
            with open(path, "wb") as f:
                f.write(f"P6\n{width} {height}\n255\n".encode())
                # BGRA -> RGB
                rgb = bytearray(width * height * 3)
                rgb[0::3] = pixels[2::4]
                rgb[1::3] = pixels[1::4]
                rgb[2::3] = pixels[0::4]
                f.write(rgb)
        print(f"frame: display {display_id} gen {generation} {width}x{height}")

    def on_audio(self, p):
        (frames,) = struct.unpack_from("<I", p, 0)
        if self.wav:
            self.wav.writeframes(p[4:4 + frames * 4])

    def on_status(self, p):
        state, speed, ips, steps, audio = struct.unpack_from("<BQQQB", p, 0)
        name = {0: "stopped", 1: "running", 2: "paused"}.get(state, state)
        limit = "unlimited" if speed == 0 else f"{speed / 1e6:.2f} MIPS/hart"
        print(f"status: {name}, {ips / 1e6:.2f} MIPS total ({limit}), "
              f"steps {steps}, audio {'on' if audio else 'off'}")


def command_loop(sock):
    for line in sys.stdin:
        parts = line.split()
        if not parts:
            continue
        cmd, args = parts[0], parts[1:]
        try:
            if cmd == "quit":
                break
            elif cmd == "key":
                send(sock, MSG_KEY, struct.pack("<BB", int(args[0]), int(args[1])))
            elif cmd == "mouse":
                display = int(args[2]) if len(args) > 2 else 0
                send(sock, MSG_MOUSE_POS,
                     struct.pack("<iii", int(args[0]), int(args[1]), display))
            elif cmd == "button":
                send(sock, MSG_MOUSE_BUTTON,
                     struct.pack("<BB", int(args[0]), int(args[1])))
            elif cmd == "wheel":
                send(sock, MSG_MOUSE_WHEEL, struct.pack("<i", int(args[0])))
            elif cmd == "motion":
                send(sock, MSG_MOUSE_MOTION,
                     struct.pack("<ii", int(args[0]), int(args[1])))
            elif cmd == "capture":
                send(sock, MSG_MOUSE_CAPTURE, struct.pack("<B", int(args[0])))
            elif cmd == "reset":
                send(sock, MSG_RESET)
            elif cmd == "speed":
                send(sock, MSG_SPEED, struct.pack("<Q", int(args[0])))
            elif cmd == "run":
                send(sock, MSG_RUN, struct.pack("<B", int(args[0])))
            elif cmd == "frame":
                payload = struct.pack("<I", int(args[0])) if args else b""
                send(sock, MSG_REQUEST_FRAME, payload)
            elif cmd == "ping":
                send(sock, MSG_PING, " ".join(args).encode())
            else:
                print("unknown command:", cmd)
        except (IndexError, ValueError) as e:
            print("bad command:", line.strip(), e)
    sock.close()


def main():
    argv = sys.argv[1:]
    frame_path = wav_path = None
    positional = []
    i = 0
    while i < len(argv):
        if argv[i] == "--frame":
            frame_path = argv[i + 1]
            i += 2
        elif argv[i] == "--wav":
            wav_path = argv[i + 1]
            i += 2
        else:
            positional.append(argv[i])
            i += 1
    host = positional[0] if positional else "127.0.0.1"
    port = int(positional[1]) if len(positional) > 1 else 6080
    sock = socket.create_connection((host, port))
    sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    client = Client(sock, frame_path, wav_path)
    threading.Thread(target=client.run, daemon=True).start()
    command_loop(sock)


if __name__ == "__main__":
    main()

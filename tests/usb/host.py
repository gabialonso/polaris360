# ============================================================================================
# A USB drive for a real Windows
# --------------------------------------------------------------------------------------------
# python3 tests/usb/host.py --windows disk.qcow2 --share folder --out folder
#
# Starts Windows in QEMU and gives it an emulated USB drive, which Windows sees as any other. The guest
# asks over HTTP for the drive to be plugged in or pulled out, and sends its results the same way. In
# the end the drive is read from Linux, which did not write it. The drive is slowed down to the speed
# of a cheap one, so that there is time to pull it out halfway. Only the files of the share folder can
# be read, and only from this computer and the virtual one.
# ============================================================================================

import argparse
import hashlib
import http.server
import json
import pathlib
import socket
import subprocess
import threading
import time
import zipfile

args = argparse.ArgumentParser()
args.add_argument("--windows", type=pathlib.Path, required=True)
args.add_argument("--share", type=pathlib.Path, required=True)
args.add_argument("--out", type=pathlib.Path, required=True)
args.add_argument("--minutes", type=int, default=25)
args = args.parse_args()
args.out.mkdir(parents=True, exist_ok=True)
sticks = {name: args.out / f"{name}.img" for name in ("pulled", "fresh")}
control = args.out / "qmp.sock"
done = threading.Event()

# ============================================================================================
# The game and the drives
# --------------------------------------------------------------------------------------------
# A made-up package with the header Polaris360 recognizes and noise after it. Each drive has one FAT32
# partition, as they are sold. One is pulled out during a copy and the other never is.
# ============================================================================================

noise = b"".join(hashlib.sha256(i.to_bytes(4, "big")).digest() for i in range(1 << 15))
game = bytearray(noise * 180)
game[:0x1800] = bytes(0x1800)
game[:4] = b"LIVE"
game[0x344:0x34C] = bytes([0, 0, 0, 2, 0, 0, 0, 2])
game[0x354:0x358] = bytes.fromhex("1234ABCD")
game[0x360:0x364] = bytes.fromhex("FFED0001")
game[0x411:0x417] = b"\0M\0a\0p"
with zipfile.ZipFile(args.share / "map.zip", "w") as archive:
    archive.writestr("map", bytes(game))

for name, serial in (("pulled", "36000001"), ("fresh", "36000002")):
    with open(sticks[name], "wb") as image:
        image.truncate(3 << 30)
    subprocess.run(["sfdisk", "-q", sticks[name]], input=b"start=2048, type=c\n", check=True)
    subprocess.run(["mkfs.vfat", "-F", "32", "-n", "POLARIS", "-i", serial, "--offset", "2048", sticks[name]],
                   check=True)

# ============================================================================================
# The virtual computer
# --------------------------------------------------------------------------------------------
# QEMU is told what to do through its control socket. Pulling the drive out takes it away at once, as
# a hand would.
# ============================================================================================

windows = subprocess.Popen([
    "qemu-system-x86_64", "-accel", "kvm", "-cpu", "host", "-smp", "4", "-m", "7G",
    "-drive", f"file={args.windows},if=ide,cache=unsafe",
    "-nic", "user,model=e1000", "-device", "qemu-xhci,id=usb",
    "-vga", "std", "-display", "none", "-qmp", f"unix:{control},server=on,wait=off",
])
channel = socket.socket(socket.AF_UNIX)
for attempt in range(100):
    try:
        channel.connect(str(control))
        break
    except OSError:
        time.sleep(0.1)
answers = channel.makefile()
answers.readline()
lock = threading.Lock()


def ask(command, **arguments):
    with lock:
        channel.sendall(json.dumps({"execute": command, "arguments": arguments}).encode())
        while True:
            answer = json.loads(answers.readline())
            if "error" in answer:
                raise RuntimeError(f"{command}: {answer['error']}")
            if "return" in answer:
                return answer["return"]


ask("qmp_capabilities")
ask("object-add", **{"qom-type": "throttle-group", "id": "slow", "limits": {"bps-write": 12 << 20}})
for name, image in sticks.items():
    ask("blockdev-add", **{"driver": "throttle", "node-name": name, "throttle-group": "slow",
                           "file": {"driver": "raw", "file": {"driver": "file", "filename": str(image)}}})


def plug(name):
    ask("device_add", driver="usb-storage", bus="usb.0", id="stick", drive=name, removable=True, serial=name)


def pull():
    ask("device_del", id="stick")


# ============================================================================================
# What the guest can ask for
# --------------------------------------------------------------------------------------------
# Every request that changes something is a POST. What fails is printed here and told to the guest.
# ============================================================================================

class Requests(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *rest):
        super().__init__(*rest, directory=args.share)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        status = 200
        try:
            if self.path in ("/plug/pulled", "/plug/fresh"):
                plug(self.path.rpartition("/")[2])
            elif self.path == "/pull":
                pull()
            elif self.path == "/results":
                (args.out / "results.zip").write_bytes(body)
            elif self.path == "/log":
                print(body.decode(errors="replace"), flush=True)
            elif self.path == "/done":
                done.set()
        except RuntimeError as error:
            print(error, flush=True)
            status = 500
        self.send_response(status)
        self.send_header("Content-Length", "0")
        self.end_headers()


server = http.server.ThreadingHTTPServer(("127.0.0.1", 8000), Requests)
threading.Thread(target=server.serve_forever, daemon=True).start()
start = time.time()
while not done.wait(20) and time.time() - start < args.minutes * 60:
    if windows.poll() is not None:
        raise SystemExit("the virtual computer closed")
    ask("screendump", filename=str(args.out / "screen.png"), format="png")
finished = done.is_set()
print(f"the guest {'finished' if finished else 'did not finish'} in {time.time() - start:.0f} s", flush=True)
ask("quit")
windows.wait(30)
if not finished:
    raise SystemExit(1)

# ============================================================================================
# What was left on the drives
# --------------------------------------------------------------------------------------------
# Read with other tools and another system than the one that wrote it. Pulling a drive out leaves a
# mark that says so, which Windows keeps until the drive is repaired. That mark is the only thing
# forgiven, and only on the drive that was pulled out.
# ============================================================================================

for name, image in sticks.items():
    partition = f"{image}@@1M"
    subprocess.run(["mdir", "-/", "-b", "-i", partition, "::"], check=True)
    copied = subprocess.run(
        ["mtype", "-i", partition, "::/Content/0000000000000000/FFED0001/00000002/map"],
        capture_output=True, check=True).stdout
    assert copied == game, f"{name}: the game on the drive is not the one that was downloaded"
    with open(image, "r+b") as drive:
        drive.seek((1 << 20) + 65)
        mark = drive.read(1)[0]
        print(f"{name}: marked as not ejected: {bool(mark & 1)}", flush=True)
        if name == "pulled":
            drive.seek(-1, 1)
            drive.write(bytes([mark & ~1]))
    whole = args.out / "partition.img"
    subprocess.run(["dd", f"if={image}", f"of={whole}", "bs=1M", "skip=1", "conv=sparse", "status=none"], check=True)
    subprocess.run(["fsck.vfat", "-n", whole], check=True)
    print(f"{name}: the drive holds the same game and has no errors", flush=True)

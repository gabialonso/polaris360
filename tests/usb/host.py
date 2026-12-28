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
stick = args.out / "stick.img"
control = args.out / "qmp.sock"
done = threading.Event()

# ============================================================================================
# The game and the drive
# --------------------------------------------------------------------------------------------
# A made-up package with the header Polaris360 recognizes and noise after it. The drive has one FAT32
# partition, as they are sold.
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

with open(stick, "wb") as image:
    image.truncate(3 << 30)
subprocess.run(["sfdisk", "-q", stick], input=b"start=2048, type=c\n", check=True)
subprocess.run(["mkfs.vfat", "-F", "32", "-n", "POLARIS", "--offset", "2048", stick], check=True)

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
ask("blockdev-add", **{"driver": "throttle", "node-name": "stick", "throttle-group": "slow",
                       "file": {"driver": "raw", "file": {"driver": "file", "filename": str(stick)}}})


def plug():
    ask("device_add", driver="usb-storage", bus="usb.0", id="stick", drive="stick", removable=True,
        serial="POLARIS360")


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
            if self.path == "/plug":
                plug()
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
# What was left on the drive
# --------------------------------------------------------------------------------------------
# Read with other tools and another system than the one that wrote it.
# ============================================================================================

partition = f"{stick}@@1M"
subprocess.run(["mdir", "-/", "-b", "-i", partition, "::"], check=True)
copied = subprocess.run(
    ["mtype", "-i", partition, "::/Content/0000000000000000/FFED0001/00000002/map"],
    capture_output=True, check=True).stdout
assert copied == game, "the game on the drive is not the one that was downloaded"
with open(stick, "rb") as image, open(args.out / "partition.img", "wb") as volume:
    image.seek(1 << 20)
    while block := image.read(4 << 20):
        volume.write(block)
subprocess.run(["fsck.vfat", "-n", args.out / "partition.img"], check=True)
print("the drive holds the same game and has no errors")

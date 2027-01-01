"""Run a benchmark under bounded fsync contention on the selected disk."""

import concurrent.futures
import os
import subprocess
import sys
import tempfile
import threading
import time


def writer(directory, stop, ready):
    block = os.urandom(128 * 1024)
    with tempfile.TemporaryFile(dir=directory) as scratch:
        for count in range(1, 65537):
            if count % 128 == 1:
                scratch.seek(0)
            scratch.write(block)
            scratch.flush()
            os.fsync(scratch.fileno())
            ready.set()
            if stop.is_set():
                return count
        raise RuntimeError("scratch write limit reached, discard run")


def run(directory, command):
    stop = threading.Event()
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        ready = [threading.Event() for _ in range(4)]
        workers = [pool.submit(writer, directory, stop, event) for event in ready]
        try:
            if not all(event.wait(10) for event in ready):
                raise RuntimeError("pressure workers failed to start")
            start = time.monotonic()
            subprocess.run(command, check=True)
        finally:
            stop.set()
        counts = [worker.result() for worker in workers]
        print(f"pressure seconds={time.monotonic() - start:.3f} syncs={counts}")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit("usage: pressure.py SCRATCH_DIRECTORY COMMAND [ARG ...]")
    run(sys.argv[1], sys.argv[2:])

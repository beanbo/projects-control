"""Замер надёжности loopback на этой машине.

Поднимает ОТДЕЛЬНЫМ процессом простейший http.server на 127.0.0.1 и делает к нему N запросов
подряд тем же urllib, каким пользуются агенты и сторожа модулей. Печатает долю отказов, их виды
и как они легли во времени.

Зачем. 10.09.2026 сторож одного из модулей намерил 4,5 % отказов на заведомо живом сервере:
мгновенный RST (WinError 10054) или молчание до таймаута, причём рвались все агенты разом.
Под подозрением сетевые фильтр-драйверы, через которые идёт loopback: adgnetworkwfpdrv
(AdGuard 8), gwdrv, ndisrd, ndiswgc, gameflt. Ядро пульта из-за этого повторяет пробу статуса
и держит гистерезис смены статуса. Скрипт нужен, чтобы сравнить долю отказов до и после
отключения драйвера и понять, лечится ли причина, а не только её следствия.

    python tools/measure-loopback.py              # 300 запросов, пауза 0.1 с
    python tools/measure-loopback.py 1000 0.05    # сколько запросов и пауза между ними
"""

import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from collections import Counter

TIMEOUT = 5.0  # как у сторожа: живой сервер отвечает за миллисекунды


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_up(port: int, deadline: float) -> bool:
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.5):
                return True
        except OSError:
            time.sleep(0.1)
    return False


def kind_of(exc: BaseException) -> str:
    if isinstance(exc, urllib.error.HTTPError):
        return f"HTTP {exc.code}"
    reason = getattr(exc, "reason", exc)
    if isinstance(reason, OSError) and getattr(reason, "winerror", None):
        return f"{type(reason).__name__} (WinError {reason.winerror})"
    return type(reason).__name__


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 300
    pause = float(sys.argv[2]) if len(sys.argv) > 2 else 0.1
    port = free_port()
    root = tempfile.mkdtemp(prefix="loopback-")
    server = subprocess.Popen(
        [sys.executable, "-m", "http.server", str(port), "--bind", "127.0.0.1"],
        cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        if not wait_up(port, time.monotonic() + 10):
            print("сервер не поднялся за 10 с")
            return 2
        # Прокси из окружения мимо: loopback должен идти напрямую.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        url = f"http://127.0.0.1:{port}/"
        kinds: Counter[str] = Counter()
        fail_at: list[float] = []
        run = longest = 0
        t_start = time.monotonic()
        for _ in range(n):
            try:
                with opener.open(url, timeout=TIMEOUT) as r:
                    r.read()
                run = 0
            except Exception as exc:  # noqa: BLE001 — нам нужен любой отказ
                kinds[kind_of(exc)] += 1
                fail_at.append(time.monotonic() - t_start)
                run += 1
                longest = max(longest, run)
            time.sleep(pause)
        took = time.monotonic() - t_start
        failed = len(fail_at)
        print(f"запросов: {n}, отказов: {failed} ({100 * failed / n:.1f} %), за {took:.0f} с")
        if kinds:
            print("виды: " + ", ".join(f"{k} × {v}" for k, v in kinds.most_common()))
            print(f"подряд максимум: {longest}")
            print("секунды отказов: " + " ".join(f"{t:.1f}" for t in fail_at[:30]))
        return 0
    finally:
        server.terminate()
        try:
            server.wait(5)
        except subprocess.TimeoutExpired:
            server.kill()


if __name__ == "__main__":
    sys.exit(main())

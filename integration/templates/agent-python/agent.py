#!/usr/bin/env python3
"""Скелет агента Projects control. Только стандартная библиотека.

Что править под проект помечено словом ПРАВИТЬ. Остальное — общая механика
контракта, её менять не нужно.

Запуск:  python agent.py
Проверка: node ..\\..\\verify-agent.mjs http://127.0.0.1:8181
"""

import json
import os
import subprocess
import threading
import time
import uuid
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlparse

# ---------------------------------------------------------------- настройки

PORT = int(os.environ.get("PC_AGENT_PORT", "8181"))
# Пусто — заголовок не проверяется. Заполните, если слушаете не только петлю.
TOKEN = os.environ.get("PC_AGENT_TOKEN", "")

# ПРАВИТЬ: логи проекта. Обычно их достаточно указать в pc-module.json —
# приложение прочитает хвост само. Здесь они нужны, только если проверка
# живости смотрит на свежесть записи.
LOG_FILES = {
    # "bot.log": r"C:\путь\к\проекту\data\log\bot.log",
}

# ПРАВИТЬ: команда перезапуска проекта.
RESTART_CMD = ["powershell", "-NoProfile", "-File", r"C:\путь\к\проекту\restart.ps1"]

CHECK_EVERY_SEC = 15  # как часто перепроверять живость (ответ /status кэшируется)


def now_iso():
    return datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")


# ------------------------------------------------------- проверка живости
# Единственное место, ради которого всё и затевалось. Наличие процесса
# уровнем ok не является: нужна настоящая проверка.


def probe():
    """Вернуть (status, status_text, status_detail).

    status — ровно одно из: err, degraded, suspect, ok, idle.
    ПРАВИТЬ целиком под проект. Примеры честных проверок:
      * HTTP-запрос к health проекта и разбор ответа;
      * возраст последней записи в логе против интервала работы проекта;
      * запрос к базе или API, которым проект и живёт.
    """
    try:
        # Пример: свежесть записи в логе.
        path = next(iter(LOG_FILES.values()), None)
        if not path or not os.path.exists(path):
            return "suspect", "Нет данных", "проверять нечем: лог не найден"
        age = time.time() - os.path.getmtime(path)
        if age > 15 * 60:
            return "suspect", "Лог молчит", f"последняя запись {int(age // 60)} мин назад"
        return "ok", "В сети", f"лог свежий, {int(age)} с назад"
    except Exception as e:  # проверка не должна ронять агента
        return "suspect", "Проверка не прошла", str(e)[:200]


_probe_lock = threading.Lock()
_probe_cache = {"at": 0.0, "value": ("suspect", "Нет данных", "ещё не проверяли")}


def probe_cached():
    with _probe_lock:
        if time.time() - _probe_cache["at"] > CHECK_EVERY_SEC:
            _probe_cache["value"] = probe()
            _probe_cache["at"] = time.time()
            _health.record(_probe_cache["value"][0])
        return _probe_cache["value"]


class Health24:
    """Полоска здоровья: 24 символа, один на час, свежий час справа."""

    LETTER = {"ok": "g", "degraded": "o", "suspect": "y", "err": "r", "idle": "."}

    def __init__(self):
        self.slots = ["."] * 24
        self.hour = None

    def record(self, status):
        h = int(time.time() // 3600)
        if self.hour is None:
            self.hour = h
        while self.hour < h:  # перешли в следующий час
            self.slots = self.slots[1:] + ["."]
            self.hour += 1
        letter = self.LETTER.get(status, ".")
        # в пределах часа держим худшее из увиденного
        rank = "royg."
        cur = self.slots[-1]
        if rank.index(letter) < rank.index(cur):
            self.slots[-1] = letter
        elif cur == ".":
            self.slots[-1] = letter

    def value(self):
        return "".join(self.slots)


_health = Health24()

# ------------------------------------------------------------------ jobs

JOBS = {}
_jobs_lock = threading.Lock()


def start_action(action_id):
    """Запустить действие. Повторный вызов во время работы отдаёт тот же job."""
    with _jobs_lock:
        for jid, j in JOBS.items():
            if j["action"] == action_id and j["state"] == "running":
                return jid
        jid = uuid.uuid4().hex[:12]
        JOBS[jid] = {"action": action_id, "state": "running", "output": "", "started": now_iso()}
    threading.Thread(target=_run_action, args=(jid, action_id), daemon=True).start()
    return jid


def list_active_jobs():
    """Список выполняющихся заданий для GET /jobs (перезахват после перезапуска пульта)."""
    with _jobs_lock:
        return [
            {"job": jid, "action": j["action"], "state": j["state"], "started": j["started"]}
            for jid, j in JOBS.items()
            if j["state"] == "running"
        ]


def _run_action(jid, action_id):
    try:
        if action_id == "restart":
            p = subprocess.run(RESTART_CMD, capture_output=True, text=True, timeout=120)
            out = (p.stdout or "") + (p.stderr or "")
            state = "done" if p.returncode == 0 else "failed"
        else:
            out, state = f"неизвестное действие {action_id}", "failed"
    except Exception as e:
        out, state = str(e), "failed"
    with _jobs_lock:
        JOBS[jid]["state"] = state
        JOBS[jid]["output"] = out[-2000:]


# ------------------------------------------------------------- хвост лога


def tail(name, nbytes=65536, before=None):
    """Хвост файла по байтам. Файл целиком не читаем никогда."""
    path = LOG_FILES.get(name)
    if not path or not os.path.exists(path):
        return None
    size = os.path.getsize(path)
    end = size if before is None else max(0, min(int(before), size))
    start = max(0, end - nbytes)
    with open(path, "rb") as f:
        f.seek(start)
        raw = f.read(end - start)
    if start > 0:  # первая строка почти всегда обрезана — выбрасываем
        nl = raw.find(b"\n")
        if nl >= 0:
            start += nl + 1
            raw = raw[nl + 1:]
        else:
            start, raw = end, b""
    return {"file": name, "size": size, "offset": start, "text": raw.decode("utf-8", "replace")}


# --------------------------------------------------------------- разделы


def build_status():
    status, text, detail = probe_cached()
    checked_at = now_iso()
    return {
        "ts": checked_at,
        "status": status,
        "status_text": text,          # до трёх слов, без техники
        "status_detail": detail,      # техническая причина одной строкой
        # ПРАВИТЬ: сторож проекта, если он есть.
        "guard": None,
        "uptime_sec": None,
        "restarts_24h": None,
        "last_restart": None,
        "restart_hint": "перезапуск занимает около 20 с, в это время проект недоступен",
        "health_24h": _health.value(),
        # ПРАВИТЬ: реальные процессы и проверки проекта (id + checked_at + fresh_for_sec позволяют
        # выбирать проверку в Настройках уведомлений и видеть устаревание замера).
        "procs": [
            {
                "id": "agent_alive",
                "name": "агент",
                "detail": "отвечает",
                "state": "жив",
                "level": "ok",
                "checked_at": checked_at,
                "fresh_for_sec": CHECK_EVERY_SEC * 3,
                "next_step": "Проверьте журнал агента и статус процесса",
            },
        ],
    }


def build_events(since=None):
    """ПРАВИТЬ: события проекта. Обычно разбор своего лога или журнала.

    dedupe — необязательный ключ схлопывания повторов; префикс `pc:` занят
    приложением, свой ключ так начинаться не должен.
    """
    events = []
    if since:
        events = [e for e in events if e["ts"] > since]
    return events


def build_vars():
    """ПРАВИТЬ: настройки, которые оператор реально меняет.

    Секреты отдаются с value: null, настоящее значение — только в reveal.
    """
    return [
        # {"name": "INVITE_LINK", "value": "https://t.me/+x", "secret": False,
        #  "source": ".env", "apply": "restart", "hot": True, "type": "url",
        #  "flag": "", "writable": True},
    ]


def reveal_var(name):
    """ПРАВИТЬ: настоящее значение секрета. Вернуть None, если такого нет."""
    return None


def put_var(name, value):
    """ПРАВИТЬ: сохранить значение в источник.

    Вернуть одно из: live, restart_required, reload_required, rejected.
    Для нередактируемых переменных вернуть None — обработчик ответит 405.
    """
    return None


def build_actions():
    return [
        {
            "id": "restart",
            "label": "Перезапустить",
            "kind": "primary",
            # В confirm.body пишем последствия, а не описание команды.
            "confirm": {"body": "Проект будет недоступен около 20 с", "verb": "Перезапустить"},
            "timeout_sec": 90,
        },
    ]


def build_data():
    """ПРАВИТЬ: от трёх до семи счётчиков и одна таблица не длиннее 50 строк.

    Опционально в table можно указать widths (например ["2fr", "100px", "80px"]).
    """
    return {"counters": [], "table": None}


# ----------------------------------------------------------------- сервер


class Handler(BaseHTTPRequestHandler):
    server_version = "pc-agent/1.0"

    def log_message(self, *args):
        pass  # не шумим в stderr на каждый опрос

    def _send(self, code, payload):
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("X-PC-Contract", "1")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _authorized(self):
        if not TOKEN:
            return True
        return self.headers.get("X-PC-Token") == TOKEN

    def do_GET(self):
        if not self._authorized():
            return self._send(401, {"error": "token"})
        u = urlparse(self.path)
        q = parse_qs(u.query)
        parts = [unquote(p) for p in u.path.strip("/").split("/") if p]

        if parts == ["status"]:
            return self._send(200, build_status())
        if parts == ["events"]:
            since = q.get("since", [None])[0]
            return self._send(200, build_events(since))
        if parts == ["vars"]:
            return self._send(200, build_vars())
        if len(parts) == 3 and parts[0] == "vars" and parts[2] == "reveal":
            v = reveal_var(parts[1])
            if v is None:
                return self._send(404, {"error": "нет такого секрета"})
            return self._send(200, {"value": v})
        if parts == ["actions"]:
            return self._send(200, build_actions())
        if parts == ["jobs"]:
            return self._send(200, list_active_jobs())
        if len(parts) == 2 and parts[0] == "jobs":
            with _jobs_lock:
                j = JOBS.get(parts[1])
            if not j:
                return self._send(404, {"error": "нет такого задания"})
            return self._send(200, {"state": j["state"], "output": j["output"]})
        if parts == ["data"]:
            return self._send(200, build_data())
        if parts == ["log"]:
            name = q.get("file", [""])[0]
            nbytes = int(q.get("bytes", ["65536"])[0])
            before = q.get("before", [None])[0]
            t = tail(name, nbytes, before)
            if t is None:
                return self._send(404, {"error": "нет такого файла"})
            return self._send(200, t)
        self._send(404, {"error": "нет такого пути"})

    def do_PUT(self):
        if not self._authorized():
            return self._send(401, {"error": "token"})
        parts = [unquote(p) for p in urlparse(self.path).path.strip("/").split("/") if p]
        if len(parts) == 2 and parts[0] == "vars":
            n = int(self.headers.get("Content-Length") or 0)
            try:
                value = json.loads(self.rfile.read(n) or b"{}").get("value")
            except ValueError:
                return self._send(400, {"error": "тело не json"})
            applied = put_var(parts[1], value)
            if applied is None:
                return self._send(405, {"error": "только чтение"})
            return self._send(200, {"applied": applied})
        self._send(404, {"error": "нет такого пути"})

    def do_POST(self):
        if not self._authorized():
            return self._send(401, {"error": "token"})
        parts = [unquote(p) for p in urlparse(self.path).path.strip("/").split("/") if p]
        if len(parts) == 2 and parts[0] == "actions":
            known = {a["id"] for a in build_actions()}
            if parts[1] not in known:
                return self._send(404, {"error": "нет такого действия"})
            return self._send(200, {"job": start_action(parts[1])})
        self._send(404, {"error": "нет такого пути"})


def main():
    probe_cached()  # первый замер до того, как придёт первый запрос
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    print(f"pc-agent: http://127.0.0.1:{PORT}/status")
    srv.serve_forever()


if __name__ == "__main__":
    main()

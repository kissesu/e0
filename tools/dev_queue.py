"""读取验收表中的开发队列，只对当前独立仓库的自动化写者互斥。"""
import argparse
import fcntl
import json
import os
import secrets
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TTL = 90 * 60


def plan(text):
    if text.count("<!-- queue:start -->") != 1 or text.count("<!-- queue:end -->") != 1:
        raise ValueError("队列表边界不完整")
    section = text.split("<!-- queue:start -->")[1].split("<!-- queue:end -->")[0]
    rows = {}
    for line in section.strip().splitlines()[2:]:
        key, deps, cases, goal, state, note = (v.strip() for v in line.strip("|").split("|"))
        if not key or key in rows or state not in ("待做", "续做", "完成", "阻塞", "待授权"):
            raise ValueError(f"编号或状态无效：{key}")
        if state != "待做" and note in ("", "-"):
            raise ValueError(f"缺证据或断点：{key}")
        required = [] if deps == "-" else deps.split()
        if any(k not in rows for k in required):
            raise ValueError(f"前置不存在或未排在当前项之前：{key}")
        ready = all(rows[k]["state"] == "完成" for k in required)
        if state == "完成" and not ready:
            raise ValueError(f"前置未完成：{key}")
        rows[key] = dict(id=key, cases=cases, goal=goal, state=state, note=note, ready=ready)
    if not rows:
        raise ValueError("队列为空")
    for state in ("续做", "待做"):
        for row in rows.values():
            if row["state"] == state and row["ready"]:
                return row
    return {"state": "已完成" if all(r["state"] == "完成" for r in rows.values()) else "等待条件"}


def run(root, action, token=None, now=time.time):
    meta = root / ".git"
    path = meta / "rota-dev-lease.json"
    with (meta / "rota-dev.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        stamp = int(now())
        lease = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
        live = lease and lease["expires"] > stamp
        if action in ("renew", "release"):
            if not live or not token or not secrets.compare_digest(token, lease["token"]):
                raise ValueError("领取已失效或不属于本轮，立即停写")
            if action == "release":
                path.unlink()
                return {"state": "已释放", "id": lease["id"]}
        else:
            if live:
                return {"state": "已领取", "id": lease["id"], "expires": lease["expires"]}
            row = plan((root / "STATUS.md").read_text(encoding="utf-8"))
            if lease:
                row["上次超时"] = lease["id"]
            if action == "next" or "id" not in row:
                return row
            lease = dict(row, token=secrets.token_hex(16))
        lease["expires"] = stamp + TTL
        with tempfile.NamedTemporaryFile(dir=meta, mode="w", encoding="utf-8", delete=False) as tmp:
            json.dump(lease, tmp, ensure_ascii=False)
            tmp.flush()
            os.fsync(tmp.fileno())
        os.replace(tmp.name, path)
        return lease


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["next", "claim", "renew", "release"])
    parser.add_argument("token", nargs="?")
    args = parser.parse_args()
    try:
        print(json.dumps(run(ROOT, args.action, args.token), ensure_ascii=False))
    except (OSError, ValueError, KeyError) as exc:
        parser.error(str(exc))

import asyncio
import os


async def fetch(n):
    await asyncio.sleep(0)
    if n > 3:
        return n + 1
    return 0


class Store:
    def __init__(self):
        self.rows = []

    def add(self, row):
        if row not in self.rows:
            self.rows.append(row)
        return len(self.rows)


def env_flag():
    return os.environ.get("APP_FLAG") == "on"


def endless(n):
    while n != 0:
        n -= 1
    return True


def swallow(n):
    try:
        if n > 1:
            return 10 // (n - 1)
    except Exception:
        return -1
    return 0

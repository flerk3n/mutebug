from functools import lru_cache

LIMIT = 10 if True else 0


def price(count, member):
    if count > LIMIT and member:
        return count * 2
    return count * 3


@lru_cache
def label(count):
    return "many" if count > 5 else "few"


def total(items):
    result = 0
    while items:
        result += items.pop()
    return result


class Basket:
    def big(self, count):
        return count >= 100


def unused(a, b):
    return a + b


def both(a, b):
    if a > b:
        return a, b
    return b, a


def when_open(hour, serve):
    if hour > 8:
        serve()

"""Runs inside pytest. Repeats each test once per break it touches, in the same session."""

import builtins
import contextlib
import copy
import importlib.machinery
import json
import operator
import os
import signal
import threading
import time

import pytest
from _pytest.assertion.rewrite import AssertionRewritingHook
from _pytest.runner import runtestprotocol

with open(os.environ["MUTEBUG_JOB"], encoding="utf-8") as f:
    job = json.load(f)
OUT = job["out"]
SKIP = set(job["skip"])
FILES = {os.path.normcase(os.path.realpath(k)): v for k, v in job["files"].items()}
LOG = os.path.join(OUT, f"log-{os.getpid()}.jsonl")


class TookTooLong(BaseException):
    pass


# Kept in a list because tools that freeze time replace every plain `monotonic` they find
CLOCK = [time.monotonic]


class Enough(BaseException):
    """Ends a repeated test at its first failing part"""


CHECKS = {int(k): v for k, v in (job.get("checks") or {}).items()}
CHECKED = {c[0] for v in CHECKS.values() for c in v}
WORDS = {"true": True, "false": False, "none": None}
SIMPLE = (int, float, str, bytes, bool, type(None))
TEXT = (str, bytes)
OPS = {
    "<": operator.lt,
    "<=": operator.le,
    ">": operator.gt,
    ">=": operator.ge,
    "+": operator.add,
    "-": operator.sub,
    "*": operator.mul,
    "/": operator.truediv,
    "//": operator.floordiv,
    "%": operator.mod,
}


class Notes:
    def __init__(self):
        self.hits = set()  # breaks whose code ran
        # Those that would have given a different value at least once. The rest can't change the
        # outcome, so nothing is repeated for them.
        self.felt = set()
        self.differed = set()  # those where that is certain, so that no false claim is made
        self.open = {}  # how often each break's code started but gave no value, as when it raises

    def mattered(self):
        return sorted(self.felt | {i for i, n in self.open.items() if n > 0})


class Switch:
    """`__mb__(id)` in the user's code asks: is this break on right now?

    Every question counts as a step. A broken test that takes far more steps than usual is
    in an endless loop. Steps, unlike seconds, don't depend on how busy the computer is.
    """

    def __init__(self):
        self.active = job["active"] or 0
        self.fired = False
        self.outside = Notes()  # while files load, and in setup shared by several tests
        self.at = self.outside
        self.steps = 0
        self.max_steps = float("inf")
        self.deadline = CLOCK[0]() + job["limit"] / 1000 if self.active else float("inf")

    def __call__(self, i):
        if self.active:
            self.step()
        else:
            self.steps += 1
            at = self.at
            at.hits.add(i)
            if i in CHECKED:
                at.open[i] = at.open.get(i, 0) + 1
            else:
                at.felt.add(i)
        if i == self.active:
            self.fired = True
            return True
        return False

    def see(self, key, value):
        if not self.active:
            for i, kind, other in CHECKS[key]:
                at = self.at
                at.open[i] = at.open.get(i, 0) - 1
                other = WORDS[other]
                # `and` and `or` agree when both sides do, which is certain in one of two cases
                same = value is other if kind == "is" else bool(value) is other
                # Below zero: code that started in one place and ended in another
                if not same or at.open[i] < 0:
                    at.felt.add(i)
                if not same and kind != "logic":
                    at.differed.add(i)
        return value

    def op(self, i, now, other, a, b):
        if self.active:
            self.step()
            if i == self.active:
                self.fired = True
                if other == "*" and (isinstance(a, TEXT) or isinstance(b, TEXT)):
                    raise TypeError("MuteBug: would repeat text a huge number of times")
                return OPS[other](a, b)
        else:
            self.steps += 1
            at = self.at
            at.hits.add(i)
            if i not in at.differed:
                same = self.agree(now, other, a, b)
                if not same:
                    at.felt.add(i)
                if same is False:
                    at.differed.add(i)
        return OPS[now](a, b)

    @staticmethod
    def agree(now, other, a, b):
        """Whether both operators give the same value, or None if that can't be known"""
        if type(a) not in SIMPLE or type(b) not in SIMPLE:
            return None
        if isinstance(a, TEXT) and now in "+-*/%":
            return None
        try:
            x, y = OPS[now](a, b), OPS[other](a, b)
            return type(x) is type(y) and x == y
        except Exception:
            return None

    def loop(self):
        self.step()

    def step(self):
        self.steps += 1
        if self.steps > self.max_steps or (
            not self.steps & 1023 and CLOCK[0]() > self.deadline
        ):
            # Leaves some room, in case the code catches this and still needs to clean up
            self.max_steps = self.steps + 1000
            self.deadline = CLOCK[0]() + 1
            raise TookTooLong("MuteBug: took too long")


# Ends in "__" because Python renames `__name` inside classes
mb = builtins.__mb__ = Switch()
_get_code = importlib.machinery.SourceFileLoader.get_code


def get_code(self, fullname):
    path = self.get_filename(fullname)
    broken = FILES.get(os.path.normcase(os.path.realpath(path)))
    if broken is None:
        return _get_code(self, fullname)
    with open(broken, encoding="utf-8") as f:
        return compile(f.read(), path, "exec", dont_inherit=True)


importlib.machinery.SourceFileLoader.get_code = get_code
_find_spec = AssertionRewritingHook.find_spec


def find_spec(self, name, path=None, target=None):
    """Pytest loads files named on its command line itself, which would skip `get_code`."""
    spec = _find_spec(self, name, path, target)
    if spec and spec.origin and os.path.normcase(os.path.realpath(spec.origin)) in FILES:
        return None
    return spec


AssertionRewritingHook.find_spec = find_spec


def stop_with_parent(pipe=os.dup(0)):
    """Ends these tests when MuteBug was stopped: it holds the other end of this open."""
    try:
        while os.read(pipe, 1):
            pass
    except OSError:
        pass
    # Tests may have started programs too. MuteBug made this the first of a group
    if os.name == "posix" and os.getpgrp() == os.getpid():
        os.killpg(os.getpid(), signal.SIGKILL)
    os._exit(1)


threading.Thread(target=stop_with_parent, daemon=True).start()


def write(entry):
    with open(LOG, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")


# Tests slower than this (in seconds) aren't repeated here. Quicker ones catch most breaks, and
# what is left gets a run of its own.
SLOW = 0.5
# The same for many repeats together: past this time, what is left is shared out over several
# runs at once
BUDGET = job.get("budget") or float("inf")
spent = [0.0]


def killed_file(i):
    return os.path.join(OUT, "killed", str(i))


class Sibling:
    """Stands in for the next test in the same place, so pytest cleans up this test fully but
    keeps setup shared by the whole file or class."""

    def __init__(self, item):
        self._item = item

    def listchain(self):
        return self._item.listchain()[:-1]

    def __getattr__(self, name):
        return getattr(self._item, name)


def switch_off(options):
    """Other plugins the project turns on that would get in the way here."""
    options.cov_source = []  # pytest-cov: measures the wrong thing and is slow
    options.no_cov = True
    if hasattr(options, "numprocesses"):  # pytest-xdist: hides tests in other processes
        options.numprocesses = 0
        options.distload = False
        options.dist = "no"
        options.tx = []


@pytest.hookimpl(wrapper=True, tryfirst=True)
def pytest_load_initial_conftests(early_config):
    switch_off(early_config.known_args_namespace)
    return (yield)


@pytest.hookimpl(wrapper=True, tryfirst=True)
def pytest_cmdline_main(config):
    switch_off(config.option)
    config.option.maxfail = 1 if job["active"] else 0
    return (yield)


counts = {"ran": 0, "failed": 0, "errors": []}
quiet_failure = [None]  # set to True by a failing part of a test
repeating = [False]


@pytest.hookimpl(tryfirst=True)
def pytest_runtest_logreport(report):
    if report.failed and quiet_failure[0] is not None:
        quiet_failure[0] = True
        if repeating[0] and report.when == "call":
            raise Enough


class Inputs:
    """Gives each round fresh copies of a test's lists and dicts, since some tests edit them."""

    def __init__(self, item):
        self.now = getattr(getattr(item, "callspec", None), "params", {})
        kinds = (list, dict, set, bytearray)
        self.saved = {k: v for k, v in self.now.items() if type(v) in kinds}
        try:
            self.saved = copy.deepcopy(self.saved)
        except Exception:
            self.saved = {}

    def reset(self):
        self.now.update(copy.deepcopy(self.saved))


def patience(usual):
    return usual * 3 + 1


@contextlib.contextmanager
def alarm(item, seconds):
    """Ends a test that waits for something that never comes. Only where the system can."""
    possible = hasattr(signal, "setitimer") and seconds != float("inf")
    main = threading.current_thread() is threading.main_thread()
    if not possible or not main or item.config.pluginmanager.hasplugin("timeout"):
        yield
        return

    def ring(*_):
        raise TookTooLong("MuteBug: took too long")

    before = signal.signal(signal.SIGALRM, ring)
    signal.setitimer(signal.ITIMER_REAL, seconds)
    try:
        yield
    except TookTooLong:
        quiet_failure[0] = True
        raise
    finally:
        signal.setitimer(signal.ITIMER_REAL, 0)
        signal.signal(signal.SIGALRM, before)


def repeat(item, inputs, active=0, steps=float("inf"), seconds=float("inf")):
    """Runs the test again and says whether it failed. Nothing is counted or shown."""
    session = item.session
    saved = session.testsfailed, session.shouldfail, session.shouldstop
    inputs.reset()
    option = item.config.option
    style = option.tbstyle
    option.tbstyle = "line"  # nobody reads these errors, and full ones are slow to build
    repeating[0] = True
    quiet_failure[0] = False
    mb.at = Notes()
    mb.fired = False
    mb.steps = 0
    mb.max_steps = steps
    mb.started = CLOCK[0]()
    mb.deadline = mb.started + seconds
    mb.active = active
    try:
        with alarm(item, seconds):
            reports = runtestprotocol(item, log=False, nextitem=Sibling(item))
    finally:
        spent[0] += CLOCK[0]() - mb.started
        option.tbstyle = style
        repeating[0] = False
        mb.active = 0
        mb.max_steps = mb.deadline = float("inf")
        session.testsfailed, session.shouldfail, session.shouldstop = saved
        failed = quiet_failure[0]
        quiet_failure[0] = None
    return failed or any(r.failed for r in reports)


@pytest.hookimpl(tryfirst=True)
def pytest_runtest_protocol(item, nextitem):
    if job["active"]:
        usual = (job.get("took") or {}).get(item.nodeid)
        if usual is None:
            return None
        # More than while repeating, since several such runs go on at once
        item.ihook.pytest_runtest_logstart(nodeid=item.nodeid, location=item.location)
        with alarm(item, patience(usual / 1000) * 2):
            runtestprotocol(item, nextitem=nextitem)
        item.ihook.pytest_runtest_logfinish(nodeid=item.nodeid, location=item.location)
        return True
    item.ihook.pytest_runtest_logstart(nodeid=item.nodeid, location=item.location)
    inputs = Inputs(item)
    mb.at = Notes()
    mb.steps = 0
    quiet_failure[0] = False
    start = CLOCK[0]()
    reports = runtestprotocol(item, log=False, nextitem=Sibling(item))
    took = CLOCK[0]() - start
    steps = mb.steps
    hits = sorted(mb.at.hits - SKIP)
    felt = [i for i in mb.at.mattered() if i not in SKIP]
    differed = sorted(mb.at.differed - SKIP)
    failed = quiet_failure[0] or any(r.failed for r in reports)
    quiet_failure[0] = None
    skipped = any(r.skipped for r in reports)
    if not skipped:
        counts["ran"] += 1
        counts["failed"] += failed
    file = str(item.path)
    if failed:
        write({"failed": item.nodeid, "file": file})
    elif hits and not skipped:
        queue = [i for i in felt if not os.path.exists(killed_file(i))]
        kills = []
        # Breaks still in doubt: they never ran again, as when the code remembers earlier
        # results, or this test is too slow to repeat
        silent = []
        later = []  # breaks there was no time for
        if took > SLOW:
            silent, queue = queue, []
        elif spent[0] > BUDGET:
            later, queue = queue, []
        unsure = bool(queue) and repeat(item, inputs)
        if queue and not unsure:
            for n, i in enumerate(queue):
                if spent[0] > BUDGET:
                    later = queue[n:]
                    break
                with open(os.path.join(OUT, f"now-{os.getpid()}"), "w") as f:
                    f.write(str(i))
                if repeat(item, inputs, i, steps * 20 + 10_000, patience(took)):
                    kills.append(i)
                elif not mb.fired:
                    silent.append(i)
            # If the test now fails with nothing broken, something leaked between rounds
            unsure = bool(kills) and repeat(item, inputs)
        if not unsure:
            for i in kills:
                with open(killed_file(i), "w", encoding="utf-8") as f:
                    f.write(item.nodeid)
        if unsure:
            later = []
        unsure = felt if unsure else silent
        write({"test": item.nodeid, "file": file, "hits": hits, "felt": felt,
               "differed": differed, "unsure": unsure, "later": later,
               "took": int(took * 1000) + 1})
    mb.at = mb.outside
    item.session._setupstate.teardown_exact(nextitem)
    for r in reports:
        item.ihook.pytest_runtest_logreport(report=r)
    item.ihook.pytest_runtest_logfinish(nodeid=item.nodeid, location=item.location)
    return True


def pytest_collection_modifyitems(items):
    only = job.get("only")
    if only:
        wanted = {f: names and set(names) for f, names in only.items()}
        items[:] = [i for i in items if not wanted.get(str(i.path)) or i.nodeid in wanted[str(i.path)]]
    if job["leave_out"]:
        leave_out = set(job["leave_out"])
        items[:] = [i for i in items if i.nodeid not in leave_out]


def pytest_collectreport(report):
    if report.failed:
        text = str(report.longrepr).strip().splitlines()
        why = [t[1:].strip() for t in text if t.startswith("E ")][:1] or text[-1:]
        counts["errors"].append(f"{report.nodeid}: {' '.join(why) or 'could not be loaded'}")


def pytest_sessionfinish(session):
    if job["active"]:
        counts["ran"] = session.testscollected
        counts["failed"] = session.testsfailed
    elif mb.outside.hits:
        entry = {"outside": sorted(mb.outside.hits), "loose": mb.outside.mattered()}
        for file in sorted({str(i.path) for i in getattr(session, "items", [])}):
            write({"file": file, **entry})
    with open(os.path.join(OUT, "done.json"), "w", encoding="utf-8") as f:
        json.dump(counts, f)

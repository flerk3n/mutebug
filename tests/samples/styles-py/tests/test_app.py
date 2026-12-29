import unittest
import pytest
from app import Store, endless, env_flag, fetch, swallow


async def test_fetch():
    assert await fetch(5) == 6
    assert await fetch(1) == 0


@pytest.fixture(scope="module")
def shared():
    return Store()


def test_shared_grows(shared):
    before = len(shared.rows)
    assert shared.add(object()) == before + 1


def test_env(monkeypatch, tmp_path):
    monkeypatch.setenv("APP_FLAG", "on")
    assert env_flag()
    (tmp_path / "x").mkdir()


class Old(unittest.TestCase):
    def setUp(self):
        self.s = Store()

    def test_add(self):
        self.assertEqual(self.s.add(1), 1)
        self.assertEqual(self.s.add(1), 1)

    def test_endless(self):
        self.assertTrue(endless(3))


def test_swallow(capsys):
    print("hi")
    assert swallow(3) == 5
    assert capsys.readouterr().out == "hi\n"

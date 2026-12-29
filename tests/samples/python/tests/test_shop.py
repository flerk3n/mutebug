import threading

import pytest
from shop import Basket, both, label, price, total, when_open


def test_price():
    assert price(20, True) == 40
    assert price(5, False) == 15


def test_label():
    # The answer is remembered, so repeating this test alone proves nothing
    assert label(9) == "many"


# This test empties its own input, so every repeat needs a fresh copy
@pytest.mark.parametrize("items", [[1, 2, 3]])
def test_total(items):
    assert total(items) == 6


def test_basket():
    assert Basket().big(500)
    assert not Basket().big(1)


def test_already_broken():
    assert price(1, True) == 0


def test_both():
    assert both(1, 2) == (2, 1)
    assert both(3, 2) == (3, 2)


def test_waits_long_if_the_shop_stays_shut():
    served = threading.Event()
    when_open(9, served.set)
    assert served.wait(20)

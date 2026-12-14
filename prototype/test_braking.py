"""tests for the braking point pop-ups in app.py (Claude). run: .venv/bin/python -m pytest -q"""
from app import BRAKE_PAIR_M, braking_text, nearest


def test_nearest_is_the_closest_within_the_window():
    assert nearest(1000.0, [900.0, 1015.0, 1200.0]) == 1015.0
    assert nearest(1000.0, [1000.0 + BRAKE_PAIR_M + 1]) is None
    assert nearest(1000.0, []) is None


def test_the_other_car_brakes_later():
    text = braking_text("A", "my lap 2", 2963.4, 312.2, "B", 2978.0, False)
    assert text.splitlines()[:3] == [
        "A: my lap 2",
        "starts braking at 2963 m, 312 km/h",
        "B brakes 15 m later (at 2978 m)",
    ]
    assert "past 20 %" in text


def test_the_other_car_brakes_earlier_or_at_the_same_point_or_not_at_all():
    assert "B brakes 20 m earlier (at 2980 m)" in braking_text("A", "x", 3000.0, 300.0, "B", 2980.0, False)
    assert "A brakes at the same point" in braking_text("B", "x", 3000.0, 300.0, "A", 3000.4, False)
    assert "A doesn't brake within 100 m of here" in braking_text("B", "x", 3000.0, 300.0, "A", None, False)


def test_an_f1_point_says_how_rough_it_is():
    text = braking_text("B", "Max VERSTAPPEN, lap 21", 3000.0, 300.0, "A", 2990.0, True)
    assert "on / off" in text and "past 20 %" not in text

"""tests for align.py (Claude). run: .venv/bin/python -m pytest -q   (from prototype/)"""
import numpy as np
import pytest

from align import STEP_M, align, delta, forward_only, grid_for, to_xy
from lap import Lap

LENGTH = 1000.0  # a 1 km track


def lap(time, pct, label="test", **channels) -> Lap:
    """a lap from plain lists. speed defaults to 50 m/s, gear to 3"""
    time = np.asarray(time, dtype=float)
    n = len(time)
    data = {"lap_dist_pct": np.asarray(pct, dtype=float)}
    data["speed"] = np.asarray(channels.pop("speed", [50.0] * n), dtype=float)
    data["gear"] = np.asarray(channels.pop("gear", [3] * n), dtype=float)
    for name, values in channels.items():
        data[name] = np.asarray(values, dtype=float)
    return Lap(
        label=label,
        number=1,
        complete=True,
        lap_time=None,
        key_sector_lines=[0.3, 0.7],
        key_sector_times=None,
        track_length_m=LENGTH,
        time=time,
        channels=data,
        position={"lat": np.linspace(50.0, 50.001, n), "lon": np.linspace(5.0, 5.001, n), "alt": np.zeros(n)},
    )


def constant(speed: float, hz: float = 60.0, offset_m: float = 0.5) -> Lap:
    """a whole lap at a constant speed, sampled from offset_m past the line"""
    distance = np.arange(offset_m, LENGTH, speed / hz)
    return lap(distance / speed, distance / LENGTH)


# ---------- forward only ----------


def test_rows_that_move_forward_are_all_kept():
    keep, events = forward_only(np.array([1.0, 2.0, 3.0]), np.array([0.0, 0.1, 0.2]))
    assert keep.tolist() == [0, 1, 2]
    assert events == []


def test_a_step_back_is_dropped_until_the_car_passes_its_furthest_point():
    # 10.0 -> 10.2 -> 10.1 (back) -> 10.15 (still behind 10.2) -> 10.3
    distance = np.array([10.0, 10.2, 10.1, 10.15, 10.3])
    keep, _ = forward_only(distance, np.arange(5) / 60)
    assert keep.tolist() == [0, 1, 4]


def test_a_long_stop_is_an_event_with_where_and_how_long():
    # stopped at 100 m for 7 s, jittering, then drives on
    time = np.concatenate([[0.0, 0.1], np.linspace(0.2, 7.1, 50), [7.2]])
    distance = np.concatenate([[99.0, 100.0], 100.0 - np.abs(np.sin(np.arange(50))) * 0.1, [101.0]])
    _, events = forward_only(distance, time)
    assert len(events) == 1
    assert events[0].distance == 100.0
    assert events[0].seconds == pytest.approx(7.1)
    assert events[0].rows == 50


def test_a_short_jitter_is_not_an_event():
    # one sample back while slow: dropped, but too short to mark
    _, events = forward_only(np.array([1.0, 1.2, 1.1, 1.3]), np.arange(4) / 60)
    assert events == []


def test_a_stop_at_the_end_of_the_lap_is_an_event():
    distance = np.array([990.0, 995.0, 994.9, 994.95, 994.9])
    time = np.array([0.0, 0.1, 2.0, 4.0, 6.0])
    _, events = forward_only(distance, time)
    assert [(e.distance, e.seconds, e.rows) for e in events] == [(995.0, pytest.approx(5.9), 3)]


# ---------- the grid ----------


def test_the_grid_runs_from_0_to_the_track_length_in_steps():
    grid = grid_for(1000.5, 1.0)
    assert grid[0] == 0.0
    assert grid[1] == 1.0
    assert grid[-1] == 1000.5
    assert grid[-2] == 1000.0


def test_a_lap_is_stretched_to_0_m_and_the_track_length():
    aligned = align(constant(50.0))
    assert aligned.grid[0] == 0.0 and aligned.grid[-1] == LENGTH
    assert aligned.time[0] == 0.0
    # 1 km at 50 m/s: 20 s, from 0 m to the end
    assert aligned.lap_time == pytest.approx(20.0, abs=1e-9)


def test_time_counts_from_0_m_not_from_iracings_timing_line():
    # real laps: time counts from iRacing's timing line, ~0.5 m before 0 m, so the first sample
    # is a bit later than the distance alone says. the grid's time starts at 0 at 0 m anyway
    base = constant(50.0)
    base.time = base.time + 0.03
    aligned = align(base)
    assert aligned.time[0] == 0.0
    assert aligned.lap_time == pytest.approx(20.0, abs=1e-9)
    assert aligned.time[aligned.index_at(500.0)] == pytest.approx(10.0)


def test_time_counts_from_0_m_not_from_the_first_sample():
    # the first sample is 0.5 m past the line: at 50 m/s that's 0.01 s in
    aligned = align(constant(50.0, offset_m=0.5))
    assert aligned.time[aligned.index_at(500.0)] == pytest.approx(10.0)


def test_continuous_channels_are_interpolated():
    # speed rising 0 -> 100 along the lap: 50 halfway
    base = constant(50.0)
    base.channels["speed"] = base.channels["lap_dist_pct"] * 100.0
    aligned = align(base)
    assert aligned.channels["speed"][aligned.index_at(500.0)] == pytest.approx(50.0, abs=0.01)


def test_gear_holds_its_last_value_instead_of_blending():
    # gear 3 for the first half, 4 after: never 3.5
    base = constant(50.0)
    base.channels["gear"] = np.where(base.channels["lap_dist_pct"] < 0.5, 3.0, 4.0)
    aligned = align(base)
    gears = aligned.channels["gear"]
    assert set(np.unique(gears)) == {3.0, 4.0}
    assert gears[aligned.index_at(499.0)] == 3.0
    assert gears[aligned.index_at(501.0)] == 4.0


def test_the_step_is_one_setting():
    assert STEP_M == 1.0
    assert len(align(constant(50.0), step_m=0.5).grid) == 2001


# ---------- delta ----------


def test_delta_is_positive_when_a_is_ahead():
    # A at 50 m/s, B at 40 m/s: A gets everywhere sooner, the gap grows to 25 - 20 = 5 s
    d = delta(align(constant(50.0)), align(constant(40.0)))
    assert d[0] == 0.0
    assert np.all(d[1:] > 0)
    assert d[-1] == pytest.approx(5.0)


def test_delta_is_negative_when_a_is_behind():
    d = delta(align(constant(40.0)), align(constant(50.0)))
    assert d[-1] == pytest.approx(-5.0)


def test_a_stop_shows_as_a_jump_in_the_delta_at_its_distance():
    # B drives like A, but stops for 7 s at 400 m (position jittering)
    a = constant(50.0)
    distance = np.arange(0.5, LENGTH, 50.0 / 60)
    time = distance / 50.0
    stop = np.searchsorted(distance, 400.0)
    jitter = 400.0 - np.abs(np.sin(np.arange(420))) * 0.1
    distance_b = np.concatenate([distance[:stop], jitter, distance[stop:]])
    time_b = np.concatenate([time[:stop], time[stop] + np.arange(420) / 60, time[stop:] + 7.0])
    b = lap(time_b, distance_b / LENGTH)

    aligned_b = align(b)
    d = delta(align(a), aligned_b)
    assert d[align(a).index_at(390.0)] == pytest.approx(0.0, abs=0.01)
    assert d[align(a).index_at(410.0)] == pytest.approx(7.0, abs=0.02)
    assert [round(e.distance) for e in aligned_b.events] == [400]


def test_laps_on_different_tracks_cannot_be_compared():
    other = constant(50.0)
    other.track_length_m = 2000.0
    other.channels["lap_dist_pct"] = other.channels["lap_dist_pct"] / 2
    with pytest.raises(ValueError):
        delta(align(constant(50.0)), align(other))


# ---------- the map ----------


def test_to_xy_is_meters_east_and_north():
    # 0.001 degrees of latitude is ~111 m everywhere. of longitude, 111 m x cos(latitude)
    x, y = to_xy(np.array([50.001]), np.array([5.001]), 50.0, 5.0)
    assert y[0] == pytest.approx(111.2, abs=0.1)
    assert x[0] == pytest.approx(111.2 * np.cos(np.radians(50.0)), abs=0.1)


# ---------- F1 laps (md-notes/f1-compare-decisions.md step 4) ----------


def f1(time, pct, length=1010.0, **channels) -> Lap:
    """an F1 lap: no lat / lon (OpenF1 has x / y / z at other moments), its own track length"""
    out = lap(time, pct, **channels)
    out.source = "openf1"
    out.track_length_m = length
    out.position = {"x": np.zeros(3), "y": np.zeros(3), "z": np.zeros(3)}
    return out


def test_a_lap_goes_on_the_length_it_is_given():
    # the same lap fraction is the same point: B's 1010 m real track on A's 1000 m
    b = f1([0.0, 10.0, 20.0], [0.0, 0.5, 1.0])
    al = align(b, length=LENGTH)
    assert al.grid[-1] == LENGTH
    assert len(al.grid) == len(grid_for(LENGTH))
    assert al.time[al.index_at(500.0)] == pytest.approx(10.0)
    # its own length when none is given
    assert align(b).grid[-1] == 1010.0


def test_an_f1_lap_and_a_sim_lap_can_be_compared_on_a_s_length():
    a = constant(50.0)  # 20 s
    b = f1([0.0, 9.0, 18.0], [0.0, 0.5, 1.0])
    d = delta(align(a), align(b, length=a.track_length_m))
    assert d[-1] == pytest.approx(-2.0, abs=0.01)  # B is 2 s quicker


def test_the_f1_brake_holds_until_the_next_sample():
    # on / off: no ramp between a sample that's off and the next that's on
    b = f1([0.0, 10.0, 20.0], [0.0, 0.5, 1.0], brake=[0.0, 1.0, 0.0])
    al = align(b, length=LENGTH)
    assert al.channels["brake"][al.index_at(250.0)] == 0.0
    assert al.channels["brake"][al.index_at(499.0)] == 0.0
    assert al.channels["brake"][al.index_at(750.0)] == 1.0


def test_a_sim_brake_is_still_interpolated():
    a = lap([0.0, 10.0, 20.0], [0.0, 0.5, 1.0], brake=[0.0, 1.0, 0.0])
    al = align(a)
    assert al.channels["brake"][al.index_at(250.0)] == pytest.approx(0.5)


def test_an_f1_lap_has_no_map_position_of_its_own():
    b = f1([0.0, 10.0, 20.0], [0.0, 0.5, 1.0])
    assert not b.has_map
    assert align(b, length=LENGTH).position == {}
    assert lap([0.0, 10.0], [0.0, 1.0]).has_map


def test_samples_are_the_forward_rows_at_their_distance():
    # row 2 goes back: not a sample. distances on the length given
    b = f1([0.0, 5.0, 6.0, 10.0, 20.0], [0.1, 0.4, 0.3, 0.5, 0.9])
    al = align(b, length=LENGTH)
    assert al.sample_rows.tolist() == [0, 1, 3, 4]
    assert al.sample_distance.tolist() == pytest.approx([100.0, 400.0, 500.0, 900.0])


def test_an_f1_lap_with_x_y_puts_them_on_the_grid_from_their_own_moments():
    # car data at 0, 10, 20 s over 0..1000 m. x / y rows at 5 s and 15 s = 250 m and 750 m
    b = f1([0.0, 10.0, 20.0], [0.0, 0.5, 1.0])
    b.position = {"x": np.array([100.0, 300.0]), "y": np.array([0.0, 40.0]), "z": np.zeros(2)}
    b.position_time = np.array([5.0, 15.0])
    al = align(b, length=LENGTH)
    assert set(al.position) == {"x", "y"}
    assert al.position["x"][al.index_at(500.0)] == pytest.approx(200.0)
    assert al.position["y"][al.index_at(500.0)] == pytest.approx(20.0)
    assert len(al.position["x"]) == len(al.grid)

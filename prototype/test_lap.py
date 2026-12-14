"""tests for lap.py (Claude): the export's format 1 layout (racedata::json). run: .venv/bin/python -m pytest -q"""
import json

import pytest

from lap import load, parse, same_lap


def exported(**changes) -> dict:
    data = {
        "format": 1,
        "source": "openf1",
        "label": "Max VERSTAPPEN, lap 21",
        "track_name": "Circuit de Spa-Francorchamps, Grand Prix",
        "track_length_m": 7004.0,
        "key_sector_lines": [0.3231, 0.7244],
        "lap": {"number": 21, "complete": True, "pit_lap": False, "lap_time": 106.168,
                "key_sector_times": [31.204, 45.697, 29.267], "start_time": 4484.73},
        "start_time": 4484.73,
        "time": [0.03, 0.39, 0.59],
        "channels": {"speed": [66.1, 69.2, 71.1], "lap_dist_pct": [0.0, 0.004, 0.006]},
        "position_time": [0.03, 0.29],
        "position": {"x": [1.0, 2.0], "y": [3.0, 4.0], "z": [5.0, 6.0]},
        "meta": {},
    }
    data.update(changes)
    return data


def test_the_header_and_the_arrays():
    lap = parse(exported())
    assert lap.label == "Max VERSTAPPEN, lap 21"
    assert lap.source == "openf1" and lap.is_f1
    assert lap.number == 21 and lap.complete
    assert lap.lap_time == 106.168
    assert lap.track_length_m == 7004.0
    assert lap.key_sector_lines == [0.3231, 0.7244]
    assert lap.key_sector_times == [31.204, 45.697, 29.267]
    assert lap.time.tolist() == [0.03, 0.39, 0.59]
    assert lap.channels["speed"].tolist() == [66.1, 69.2, 71.1]
    # position has its own times
    assert lap.position_time.tolist() == [0.03, 0.29]
    assert lap.position["x"].tolist() == [1.0, 2.0]
    assert not lap.has_map


def test_a_sim_lap_has_a_map():
    lap = parse(exported(source="iracing", position={"lat": [50.0], "lon": [5.0], "alt": [400.0]}))
    assert not lap.is_f1
    assert lap.has_map


def test_an_incomplete_lap_has_no_times():
    data = exported()
    data["lap"] = {"number": 12, "complete": False, "pit_lap": True}
    lap = parse(data)
    assert lap.lap_time is None and lap.key_sector_times is None


@pytest.mark.parametrize("format_", [None, 2])
def test_an_old_or_newer_export_is_refused(format_):
    data = exported()
    if format_ is None:
        del data["format"]  # the old layout had none
    else:
        data["format"] = format_
    with pytest.raises(ValueError, match="export the lap again"):
        parse(data)


def test_load_reads_a_file(tmp_path):
    path = tmp_path / "f1-9135-1-lap21.json"
    path.write_text(json.dumps(exported()))
    assert load(str(path)).label == "Max VERSTAPPEN, lap 21"


# ---------- which lap: any two laps compare, except a lap against itself ----------


def f1_meta(session=9135, driver=1) -> dict:
    return {"session": {"session_key": session}, "driver": {"driver_number": driver}}


def sim(number=2, session=1794869519, driver=4242) -> dict:
    data = exported(source="iracing", position={"lat": [50.0], "lon": [5.0], "alt": [400.0]},
                    meta={"session_id": session, "driver_id": driver})
    data["lap"] = dict(data["lap"], number=number)
    return data


def test_the_key_is_source_session_driver_lap():
    assert parse(exported(meta=f1_meta())).key == ("openf1", 9135, 1, 21)
    assert parse(sim()).key == ("iracing", 1794869519, 4242, 2)


def test_a_lap_against_itself_is_the_same_lap():
    # e.g. the same file twice, or two exports of one lap
    assert same_lap(parse(exported(meta=f1_meta())), parse(exported(meta=f1_meta())))
    assert same_lap(parse(sim()), parse(sim()))


def test_every_other_pair_is_allowed():
    me = parse(sim(number=2))
    assert not same_lap(me, parse(sim(number=1)))  # my own other lap
    assert not same_lap(me, parse(sim(session=1775885588)))  # my lap 2 of another session
    assert not same_lap(me, parse(sim(driver=7)))  # a friend's lap 2 in the same session
    ver = parse(exported(meta=f1_meta()))
    assert not same_lap(me, ver)  # sim vs F1
    assert not same_lap(ver, parse(exported(meta=f1_meta(driver=16))))  # another F1 driver
    data = exported(meta=f1_meta())
    data["lap"] = dict(data["lap"], number=18)
    assert not same_lap(ver, parse(data))  # his other lap

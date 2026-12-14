"""the v1 comparison screen (md/PRODUCT.md), prototyped: two laps on one distance axis.

  .venv/bin/python app.py data/sim-<session>-lap<a>.json data/f1-<session>-<driver>-lap<b>.json [--step 1.0]

lap A is "me": the delta is positive when A is ahead. any two laps: sim or F1 (OpenF1), yours or
not. the only pair refused is a lap against itself. the map draws a sim lap's line (A first); two
F1 laps: lap A's own x / y
- both laps on lap A's track length: the same lap fraction is the same point
- F1 laps: dots at the real samples (~4 a second), lines between them are assumed. the F1 brake is
  on / off. only what a source has: no F1 steering or clutch
- move the mouse over the charts or the map: one cursor, both cars at that distance
- tabs: the full lap, or one sector (charts and map show only that sector)
- play: a race from the start of the view. both cars leave together and each moves by its own
  recorded time, so they separate where one is faster. two cursors on the charts
throwaway (md-notes/lap-compare-decisions.md): the real screen is Tauri + uPlot.
"""
import argparse
import math
import sys
import time

import numpy as np
import pyqtgraph as pg
from PyQt6 import QtCore, QtGui, QtWidgets

import align
from lap import Lap, load, same_lap

COLOR_A = (66, 135, 245)
COLOR_B = (245, 140, 50)
SHARED_CURSOR = pg.mkPen((220, 220, 220), width=1, style=QtCore.Qt.PenStyle.DotLine)
SECTOR_PEN = pg.mkPen((110, 110, 110), width=1, style=QtCore.Qt.PenStyle.DashLine)
# half the width of an event's shaded band, m
EVENT_HALF_WIDTH_M = 8.0
# playback: speeds offered, the default, how often the cars move (ms)
PLAY_SPEEDS = ["0.25x", "0.5x", "1x", "2x"]
PLAY_DEFAULT = "0.5x"
PLAY_TICK_MS = 30
# sector map details
CORNER_WINDOW_M = 150.0  # a corner = the slowest point within this distance either side
CORNER_MIN_DROP = 25 / 3.6  # ... at least this much slower than the fastest point around it
BRAKE_ON = 0.2  # a braking point: the pedal goes past this
BRAKE_PAIR_M = 100.0  # the other car's braking point counts as "the same corner" within this
DISTANCE_TICK_M = 100.0
DISTANCE_LABEL_M = 500.0
SECTOR_LINE_HALF_M = 22.0  # half the length of a start / end line drawn across the track
# F1 charts: dots at the real samples for these channels. the brake is drawn on / off
F1_DOT_CHANNELS = {"speed", "rpm", "throttle"}
F1_DOT_SIZE = 4
# the chart column scrolls: each chart this tall, px (the delta a bit shorter)
CHART_HEIGHT = 260
DELTA_HEIGHT = 200
LEFT_AXIS_WIDTH = 78  # room for "12000 rpm", and every chart's x axis lines up
NO_DATA = QtGui.QColor(60, 60, 60)
NO_DATA_TEXT = QtGui.QColor(130, 130, 130)


def pen(color, width=1.5, dashed=False, dotted=False):
    style = QtCore.Qt.PenStyle.SolidLine
    if dashed:
        style = QtCore.Qt.PenStyle.DashLine
    if dotted:
        style = QtCore.Qt.PenStyle.DotLine
    return pg.mkPen(color, width=width, style=style)


def km_h(values):
    return values * 3.6


def percent(values):
    return values * 100.0


# name, axis unit, channel, convert, the channel for what the car got (drawn dashed) or None
CHARTS = [
    ("speed", "km/h", "speed", km_h, None),
    ("throttle", "%", "throttle", percent, "throttle_car"),
    ("brake", "%", "brake", percent, "brake_car"),
    ("gear", "", "gear", lambda v: v, None),
    ("rpm", "rpm", "rpm", lambda v: v, None),
    ("steering", "°", "steering", np.degrees, None),
]


class Inputs(QtWidgets.QWidget):
    """one car's inputs: wheel angle, throttle / brake / clutch bars, gear, speed"""

    def __init__(self, title: str, color):
        super().__init__()
        self.title = title
        self.color = QtGui.QColor(*color)
        self.values = {"steering": 0.0, "throttle": 0.0, "brake": 0.0, "clutch": 0.0, "gear": 0, "speed": 0.0}
        self.setMinimumSize(220, 150)

    def show_values(self, values: dict):
        self.values = values
        self.update()

    def paintEvent(self, _event):
        p = QtGui.QPainter(self)
        p.setRenderHint(QtGui.QPainter.RenderHint.Antialiasing)
        p.fillRect(self.rect(), QtGui.QColor(24, 24, 24))
        p.setPen(self.color)
        p.drawText(8, 16, self.title)

        # the wheel: a ring and a spoke turned by the steering angle (positive = left in iRacing).
        # None: the source doesn't have it (F1): a grey ring and "no data", never a 0
        size = min(self.height() - 40, 100)
        cx, cy = 10 + size / 2, 28 + size / 2
        steering = self.values["steering"]
        p.setPen(QtGui.QPen(QtGui.QColor(200, 200, 200) if steering is not None else NO_DATA, 6))
        p.drawEllipse(QtCore.QPointF(cx, cy), size / 2 - 4, size / 2 - 4)
        if steering is None:
            p.setPen(NO_DATA_TEXT)
            p.drawText(QtCore.QRectF(cx - 40, cy - 8, 80, 16), QtCore.Qt.AlignmentFlag.AlignCenter, "no data")
        else:
            p.save()
            p.translate(cx, cy)
            p.rotate(-math.degrees(steering))
            p.setPen(QtGui.QPen(self.color, 5))
            p.drawLine(QtCore.QPointF(0, 0), QtCore.QPointF(0, -(size / 2 - 4)))
            p.restore()
            p.setPen(QtGui.QColor(200, 200, 200))
            p.drawText(QtCore.QRectF(cx - 40, cy + size / 2, 80, 16), QtCore.Qt.AlignmentFlag.AlignCenter,
                       f"{math.degrees(steering):+.0f} deg")

        # bars: throttle, brake, clutch, 0..1
        x0 = 20 + size
        for i, (name, color) in enumerate([("throttle", (60, 200, 90)), ("brake", (230, 60, 60)),
                                           ("clutch", (90, 140, 255))]):
            x = x0 + i * 26
            p.setPen(QtGui.QColor(90, 90, 90) if self.values[name] is not None else NO_DATA)
            p.setBrush(QtCore.Qt.BrushStyle.NoBrush)
            p.drawRect(QtCore.QRectF(x, 28, 18, size))
            if self.values[name] is None:
                # "no data" written up the empty bar
                p.save()
                p.translate(x + 13, 28 + size / 2)
                p.rotate(-90)
                p.setPen(NO_DATA_TEXT)
                p.drawText(QtCore.QRectF(-size / 2, -8, size, 16), QtCore.Qt.AlignmentFlag.AlignCenter, "no data")
                p.restore()
            else:
                value = float(np.clip(self.values[name], 0.0, 1.0))
                p.setPen(QtCore.Qt.PenStyle.NoPen)
                p.setBrush(QtGui.QColor(*color))
                p.drawRect(QtCore.QRectF(x, 28 + size * (1 - value), 18, size * value))
            p.setPen(QtGui.QColor(170, 170, 170))
            p.drawText(QtCore.QRectF(x - 4, 30 + size, 26, 14), QtCore.Qt.AlignmentFlag.AlignCenter, name[0].upper())

        # gear and speed
        p.setPen(QtGui.QColor(235, 235, 235))
        font = p.font()
        font.setPointSize(26)
        font.setBold(True)
        p.setFont(font)
        gear = int(self.values["gear"])
        p.drawText(QtCore.QRectF(x0 + 80, 26, 60, 40), QtCore.Qt.AlignmentFlag.AlignCenter,
                   {-1: "R", 0: "N"}.get(gear, str(gear)))
        font.setPointSize(11)
        font.setBold(False)
        p.setFont(font)
        p.drawText(QtCore.QRectF(x0 + 70, 70, 80, 20), QtCore.Qt.AlignmentFlag.AlignCenter,
                   f"{self.values['speed'] * 3.6:.0f} km/h")
        p.end()


def short(lap: Lap) -> str:
    return lap.label


def held(distance: np.ndarray, values: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """a line that keeps each sample's value until the next sample, then jumps (no ramps)"""
    return np.repeat(distance, 2)[1:], np.repeat(values, 2)[:-1]


def chart_info(name: str, car_channel, any_f1: bool, has_f1_line: bool) -> str:
    """the (i) text of a chart: what its lines mean"""
    parts = []
    if car_channel:
        parts.append("solid = the driver's pedal, dashed = what the car got (ABS, auto blip)")
    if any_f1:
        if not has_f1_line:
            parts.append("F1: no data (OpenF1 doesn't send it)")
        elif name in F1_DOT_CHANNELS:
            parts.append("F1: dots = real samples (~4 a second), the lines between them are assumed")
        if name == "throttle":
            parts.append("F1 throttle = engine power used (power %), not the pedal")
        if name == "brake":
            parts.append("F1 brake: on / off, changes only at a real sample")
    return "\n".join(parts) or f"{name} at each distance"


class UnitAxis(pg.AxisItem):
    """an axis whose numbers carry their unit ("75 %", "234 km/h", "800 m"), one level of ticks only"""

    def __init__(self, orientation: str, unit: str):
        super().__init__(orientation)
        self.unit = unit
        self.enableAutoSIPrefix(False)  # 12000 rpm, not 12 with a "k" elsewhere

    def tickValues(self, minVal, maxVal, size):
        # only the major ticks: ~5 numbers on a chart, not a crowd
        return super().tickValues(minVal, maxVal, size)[:1]

    def tickStrings(self, values, scale, spacing):
        decimals = max(0, -int(math.floor(math.log10(spacing)))) if spacing > 0 else 0
        sep = "" if self.unit in ("°", "") else " "
        return [f"{v * scale:.{decimals}f}{sep}{self.unit}" for v in values]


class ChartsView(pg.GraphicsLayoutWidget):
    """the chart column inside a scroll area: the wheel scrolls the page, Ctrl + wheel zooms"""

    def wheelEvent(self, event):
        if event.modifiers() & QtCore.Qt.KeyboardModifier.ControlModifier:
            super().wheelEvent(event)  # to the charts: zoom the distance axis
        else:
            event.ignore()  # up to the scroll area: scroll


class InfoText(QtWidgets.QGraphicsTextItem):
    """a chart's label text that pops up its details when hovered or clicked"""

    def __init__(self, parent):
        super().__init__(parent)
        self.info = ""
        self.setAcceptHoverEvents(True)
        self.setCursor(QtCore.Qt.CursorShape.PointingHandCursor)

    def show_info(self):
        if self.info:
            QtWidgets.QToolTip.showText(QtGui.QCursor.pos(), self.info)

    def hoverEnterEvent(self, event):
        self.show_info()

    def hoverLeaveEvent(self, event):
        QtWidgets.QToolTip.hideText()

    def mousePressEvent(self, event):
        # a click shows it too, and doesn't start a drag of the chart
        self.show_info()
        event.accept()


def set_label(plot, text: str, info: str):
    """one short label at the top left of a chart, and an (i): hover or click it for the details"""
    if isinstance(plot, pg.PlotWidget):
        plot = plot.getPlotItem()
    label = plot.titleLabel
    if not isinstance(label.item, InfoText):
        # swap pyqtgraph's plain text item for one that answers the mouse
        label.item.setVisible(False)
        label.item = InfoText(label)
    label.item.info = info
    text = "RPM" if text == "rpm" else text[:1].upper() + text[1:]
    plot.setTitle(f"{text}&nbsp;&nbsp;<span style='color: #8ab4f8'>ⓘ</span>", justify="left", size="10pt")


def fmt_time(seconds) -> str:
    return "-" if seconds is None else f"{seconds:.3f}"


def corners(speed: np.ndarray, grid: np.ndarray, lo: float, hi: float) -> list[int]:
    """grid indexes of the slowest point of each corner between lo and hi (lap A's speed)"""
    step = grid[1] - grid[0]
    half = int(CORNER_WINDOW_M / step)
    found = []
    for i in range(int(lo / step), min(int(hi / step), len(speed) - 1) + 1):
        window = speed[max(0, i - half):i + half + 1]
        if speed[i] == window.min() and window.max() - speed[i] >= CORNER_MIN_DROP:
            if not found or i - found[-1] > half:
                found.append(i)
    return found


def braking_points(brake: np.ndarray, i0: int, i1: int) -> list[int]:
    """grid indexes where the pedal goes past BRAKE_ON, between i0 and i1"""
    on = brake[i0:i1 + 1] >= BRAKE_ON
    return [i0 + int(i) for i in np.flatnonzero(on[1:] & ~on[:-1]) + 1]


def nearest(distance: float, others: list[float], within: float = BRAKE_PAIR_M) -> float | None:
    """the other car's braking point closest to this one, if it's within `within` m"""
    if not others:
        return None
    closest = min(others, key=lambda other: abs(other - distance))
    return closest if abs(closest - distance) <= within else None


def braking_text(tag: str, label: str, distance: float, speed_kmh: float, other_tag: str,
                 other: float | None, is_f1: bool) -> str:
    """what a braking point's pop-up says"""
    lines = [f"{tag}: {label}", f"starts braking at {distance:.0f} m, {speed_kmh:.0f} km/h"]
    if other is None:
        lines.append(f"{other_tag} doesn't brake within {BRAKE_PAIR_M:.0f} m of here")
    elif abs(other - distance) < 1.0:
        lines.append(f"{other_tag} brakes at the same point")
    else:
        lines.append(f"{other_tag} brakes {abs(other - distance):.0f} m {'later' if other > distance else 'earlier'}"
                     f" (at {other:.0f} m)")
    if is_f1:
        lines.append("F1 brake is on / off, ~4 samples a second: the real point can be up to one sample"
                     " earlier (~20 m at 300 km/h)")
    else:
        lines.append(f"braking point = the pedal goes past {BRAKE_ON * 100:.0f} %")
    return "\n".join(lines)


def show_tip(text: str):
    if text:
        QtWidgets.QToolTip.showText(QtGui.QCursor.pos(), text)


class Window(QtWidgets.QMainWindow):
    def __init__(self, lap_a: Lap, lap_b: Lap, step_m: float):
        super().__init__()
        self.laps = (lap_a, lap_b)
        self.length = lap_a.track_length_m
        # both on lap A's length: a real 7004 m F1 lap lines up with iRacing's 6929 m by lap fraction
        self.aligned = tuple(align.align(lap, step_m, length=self.length) for lap in self.laps)
        self.delta = align.delta(*self.aligned)
        # the lap whose line the map draws: A if it has one, else B. an F1 lap is placed on it
        # the lap whose line the map draws: a sim lap (A first), else lap A's own F1 x / y. the
        # other lap, if it has no line of its own, is placed on it
        self.map_lap = next((k for k, lap in enumerate(self.laps) if lap.has_map),
                            0 if "x" in self.aligned[0].position else None)
        if self.map_lap is None:
            raise SystemExit("no map: lap A has no position data")
        self.setWindowTitle(f"Lap comparison: {lap_a.label} vs {lap_b.label}")
        # where each sector starts and ends, m: [0, S2 line, S3 line, ..., track length]
        self.bounds = [0.0] + [line * self.length for line in lap_a.key_sector_lines] + [self.length]
        self.view = (0.0, self.length)
        self.view_index = 0
        self.positions = [0.0, 0.0]  # where each car is, m (the same when not racing)
        # the race: seconds since the start of the view, None when there's no race (mouse mode)
        self.race_clock = None
        self.playing = False
        self.timer = QtCore.QTimer(self)
        self.timer.setInterval(PLAY_TICK_MS)
        self.timer.timeout.connect(self._tick)

        central = QtWidgets.QWidget()
        outer = QtWidgets.QVBoxLayout(central)
        outer.setContentsMargins(6, 6, 6, 6)
        outer.addWidget(self._tabs())
        outer.addWidget(self._header())
        split = QtWidgets.QHBoxLayout()
        outer.addLayout(split, 1)

        left = QtWidgets.QVBoxLayout()
        left.addWidget(self._map(), 3)
        inputs = QtWidgets.QHBoxLayout()
        self.inputs = (Inputs(f"A  {short(lap_a)}", COLOR_A), Inputs(f"B  {short(lap_b)}", COLOR_B))
        inputs.addWidget(self.inputs[0])
        inputs.addWidget(self.inputs[1])
        left.addLayout(inputs, 1)
        self.table = self._sector_table()
        left.addWidget(self.table)
        self.readout = QtWidgets.QLabel()
        self.readout.setStyleSheet("font-family: Menlo, monospace;")
        left.addWidget(self.readout)
        left.addWidget(self._controls())
        split.addLayout(left, 2)
        scroll = QtWidgets.QScrollArea()
        scroll.setWidgetResizable(True)
        scroll.setHorizontalScrollBarPolicy(QtCore.Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        scroll.setFrameShape(QtWidgets.QFrame.Shape.NoFrame)
        scroll.setWidget(self._charts())
        split.addWidget(scroll, 3)

        self.setCentralWidget(central)
        self.setStyleSheet("QMainWindow, QWidget { background: #111; color: #ddd; }"
                           " QTableWidget { gridline-color: #333; } QHeaderView::section { background: #222; color: #bbb; }"
                           " QTabBar::tab { background: #222; color: #bbb; padding: 6px 22px; }"
                           " QTabBar::tab:selected { background: #3a3a3a; color: #fff; }"
                           " QPushButton { background: #2a2a2a; border: 1px solid #444; padding: 4px 10px; }"
                           " QScrollBar:vertical { background: #161616; width: 12px; }"
                           " QScrollBar::handle:vertical { background: #3a3a3a; border-radius: 5px; min-height: 40px; }"
                           " QScrollBar::add-line, QScrollBar::sub-line { height: 0; }"
                           " QToolTip { background: #2b2b2b; color: #eee; border: 1px solid #555; padding: 6px;"
                           " font-size: 12px; }")
        QtGui.QShortcut(QtGui.QKeySequence(QtCore.Qt.Key.Key_Space), self, activated=self.toggle_play)
        self.set_view(0)

    # ---------- tabs, header, controls, sector table ----------

    def _tabs(self):
        tabs = QtWidgets.QTabBar()
        tabs.addTab("Full lap")
        for i in range(len(self.bounds) - 1):
            tabs.addTab(f"S{i + 1}")
        tabs.currentChanged.connect(self.set_view)
        self.tab_bar = tabs
        return tabs

    def _header(self):
        a, b = self.laps
        gap = None if a.lap_time is None or b.lap_time is None else b.lap_time - a.lap_time
        label = QtWidgets.QLabel(
            f"<span style='color: rgb{COLOR_A}'>A: {a.label}  {fmt_time(a.lap_time)} s</span>"
            f"&nbsp;&nbsp;&nbsp;<span style='color: rgb{COLOR_B}'>B: {b.label}  {fmt_time(b.lap_time)} s</span>"
            f"&nbsp;&nbsp;&nbsp;<span style='color: #ddd'>B - A: {'-' if gap is None else f'{gap:+.3f}'} s"
            f" (positive = A ahead)</span>"
        )
        label.setStyleSheet("font-size: 14px; padding: 4px;")
        return label

    def _controls(self):
        row = QtWidgets.QWidget()
        layout = QtWidgets.QHBoxLayout(row)
        layout.setContentsMargins(0, 4, 0, 0)
        self.play_button = QtWidgets.QPushButton("Play")
        self.play_button.setFixedWidth(80)
        self.play_button.clicked.connect(self.toggle_play)
        stop = QtWidgets.QPushButton("Stop")
        stop.setFixedWidth(70)
        stop.clicked.connect(self.end_race)
        self.speed = QtWidgets.QComboBox()
        self.speed.addItems(PLAY_SPEEDS)
        self.speed.setCurrentText(PLAY_DEFAULT)
        for widget in (self.play_button, stop, self.speed):
            widget.setFocusPolicy(QtCore.Qt.FocusPolicy.NoFocus)  # space is the shortcut
        self.race_label = QtWidgets.QLabel()
        self.race_label.setStyleSheet("font-family: Menlo, monospace;")
        layout.addWidget(self.play_button)
        layout.addWidget(stop)
        layout.addWidget(self.speed)
        layout.addWidget(self.race_label, 1)
        return row

    def _sector_table(self):
        a, b = self.laps
        count = len(a.key_sector_lines) + 1
        table = QtWidgets.QTableWidget(3, count + 1)
        table.setHorizontalHeaderLabels([f"S{i + 1}" for i in range(count)] + ["Lap"])
        table.setVerticalHeaderLabels(["A", "B", "B - A"])
        rows_a = (a.key_sector_times or [None] * count) + [a.lap_time]
        rows_b = (b.key_sector_times or [None] * count) + [b.lap_time]
        for col in range(count + 1):
            ta, tb = rows_a[col], rows_b[col]
            table.setItem(0, col, QtWidgets.QTableWidgetItem(fmt_time(ta)))
            table.setItem(1, col, QtWidgets.QTableWidgetItem(fmt_time(tb)))
            diff = "-" if ta is None or tb is None else f"{tb - ta:+.3f}"
            table.setItem(2, col, QtWidgets.QTableWidgetItem(diff))
        table.setEditTriggers(QtWidgets.QAbstractItemView.EditTrigger.NoEditTriggers)
        table.horizontalHeader().setSectionResizeMode(QtWidgets.QHeaderView.ResizeMode.Stretch)
        table.setFixedHeight(120)
        return table

    # ---------- the map ----------

    def _map(self):
        plot = pg.PlotWidget()
        plot.setAspectLocked(True)
        plot.hideAxis("left")
        plot.hideAxis("bottom")
        self.map_plot = plot
        # every row of each lap with a line of its own, for drawing: x, y, distance. None: placed on
        # the map lap's line. and on the grid, for the markers and the details: a lap without its own
        # line uses the map lap's (the same grid index is the same lap fraction)
        base = self.laps[self.map_lap]
        self.map_raw = [None, None]
        self.map_grid_xy = [None, None]
        if base.has_map:
            self.origin = (float(base.position["lat"][0]), float(base.position["lon"][0]))
            for k, (lap, al) in enumerate(zip(self.laps, self.aligned)):
                if lap.has_map:
                    x, y = align.to_xy(lap.position["lat"], lap.position["lon"], *self.origin)
                    self.map_raw[k] = (x, y, lap.channels["lap_dist_pct"] * self.length)
                    self.map_grid_xy[k] = align.to_xy(al.position["lat"], al.position["lon"], *self.origin)
        else:
            # two F1 laps: lap A's own x / y, scaled to meters (its line is as long as the track)
            al = self.aligned[self.map_lap]
            x, y = al.position["x"], al.position["y"]
            scale = self.length / float(np.sum(np.hypot(np.diff(x), np.diff(y))))
            x, y = (x - x[0]) * scale, (y - y[0]) * scale
            self.map_raw[self.map_lap] = (x, y, al.grid)
            self.map_grid_xy[self.map_lap] = (x, y)
        self.map_xy = self.map_grid_xy[self.map_lap]
        self.map_grid_xy = [xy if xy is not None else self.map_xy for xy in self.map_grid_xy]
        # B first and thin, A on top: where the lines differ both show
        self.map_lines = [None, None]
        for k, width in ((1, 2.0), (0, 3.0)):
            self.map_lines[k] = plot.plot([], [], pen=pen((COLOR_A, COLOR_B)[k], width))
        self.map_details = []  # everything drawn for the current view, removed on a tab change
        self.markers = []
        for color in (COLOR_A, COLOR_B):
            marker = pg.ScatterPlotItem(size=14, pen=pg.mkPen("w", width=1.5), brush=pg.mkBrush(*color))
            marker.setZValue(10)
            plot.addItem(marker)
            self.markers.append(marker)
        plot.scene().sigMouseMoved.connect(lambda pos: self._map_moved(plot, pos))
        return plot

    def _detail(self, item):
        self.map_plot.addItem(item)
        self.map_details.append(item)

    def _text(self, text, x, y, color=(200, 200, 200), anchor=(0.5, 0.5), size=9):
        item = pg.TextItem(text, color=color, anchor=anchor)
        font = QtGui.QFont()
        font.setPointSize(size)
        item.setFont(font)
        item.setPos(x, y)
        item.setZValue(5)
        self._detail(item)

    def _across(self, i: int):
        """a short line across the track at grid point i (the map lap's line), and a point beside it"""
        gx, gy = self.map_xy
        j = min(i + 3, len(gx) - 1)
        k = max(i - 3, 0)
        dx, dy = gx[j] - gx[k], gy[j] - gy[k]
        norm = math.hypot(dx, dy) or 1.0
        nx, ny = -dy / norm, dx / norm
        x, y = gx[i], gy[i]
        line = ([x - nx * SECTOR_LINE_HALF_M, x + nx * SECTOR_LINE_HALF_M],
                [y - ny * SECTOR_LINE_HALF_M, y + ny * SECTOR_LINE_HALF_M])
        beside = (x + nx * SECTOR_LINE_HALF_M * 2.2, y + ny * SECTOR_LINE_HALF_M * 2.2)
        return line, beside

    def _draw_map(self):
        for item in self.map_details:
            self.map_plot.removeItem(item)
        self.map_details = []
        lo, hi = self.view
        a = self.aligned[0]
        i0, i1 = a.index_at(lo), a.index_at(hi)

        # the laps: every row in view (stops and spins included)
        for k, raw in enumerate(self.map_raw):
            if raw is None:
                continue
            x, y, d = raw
            inside = (d >= lo) & (d <= hi)
            self.map_lines[k].setData(x[inside], y[inside])

        # sector lines across the track: start / finish and every sector line in view
        for n, distance in enumerate(self.bounds[:-1]):
            if not lo <= distance < hi:  # the line at hi is the view's end, labeled below
                continue
            (lx, ly), (tx, ty) = self._across(a.index_at(distance))
            self._detail(pg.PlotDataItem(lx, ly, pen=pen((240, 240, 240), 3)))
            self._text("start / finish" if n == 0 else f"S{n + 1}", tx, ty, color=(240, 240, 240), size=10)
        if self.view_index:
            (lx, ly), (tx, ty) = self._across(i1)
            self._detail(pg.PlotDataItem(lx, ly, pen=pen((240, 240, 240), 3)))
            label = f"end (S{self.view_index + 1})" if hi < self.length else "finish"
            self._text(label, tx, ty, color=(240, 240, 240), size=10)

        if self.view_index == 0:
            info = "every row of the lap: stops and spins included"
            if any(raw is None for raw in self.map_raw):
                other, line = "AB"[1 - self.map_lap], "AB"[self.map_lap]
                info += f"\n{other} has no line here: it's placed on {line}'s line by lap fraction"
            set_label(self.map_plot, "map", info)
        else:
            self._sector_details(i0, i1)
            set_label(self.map_plot, f"map: S{self.view_index}",
                      "numbers: each car's lowest speed in the corner (A / B, km/h)\n"
                      "▲ where each car starts braking\n"
                      f"ticks every {DISTANCE_TICK_M:.0f} m along the line")

        # stops and spins in view
        for aligned, (gx, gy), color in zip(self.aligned, self.map_grid_xy, (COLOR_A, COLOR_B)):
            for event in aligned.events:
                if lo <= event.distance <= hi:
                    i = aligned.index_at(event.distance)
                    self._detail(pg.ScatterPlotItem([gx[i]], [gy[i]], size=18, pen=pen(color, 2), brush=None))

        # fit the view: only what's in it
        lines = [raw for raw in self.map_raw if raw is not None]
        xs = np.concatenate([x[(d >= lo) & (d <= hi)] for x, _, d in lines])
        ys = np.concatenate([y[(d >= lo) & (d <= hi)] for _, y, d in lines])
        self.map_plot.getViewBox().setRange(xRange=(xs.min(), xs.max()), yRange=(ys.min(), ys.max()),
                                            padding=0.08)

    def _sector_details(self, i0: int, i1: int):
        (ax, ay), (bx, by) = self.map_grid_xy
        a, b = self.aligned
        grid = a.grid
        step = grid[1] - grid[0]
        # distance ticks along lap A's line
        ticks = [i for i in range(i0, i1 + 1) if grid[i] % DISTANCE_TICK_M < step]
        self._detail(pg.ScatterPlotItem(ax[ticks], ay[ticks], size=4, pen=None, brush=pg.mkBrush(150, 150, 150)))
        for i in ticks:
            if grid[i] % DISTANCE_LABEL_M < step and i - i0 > 50 and i1 - i > 50:
                (_, _), (tx, ty) = self._across(i)
                self._text(f"{grid[i]:.0f} m", tx, ty, color=(130, 130, 130), size=8)
        # corners: the slowest point, both cars' minimum speed there
        half = int(CORNER_WINDOW_M / step)
        for i in corners(a.channels["speed"], grid, grid[i0], grid[i1]):
            near = slice(max(i0, i - half // 2), min(i1, i + half // 2) + 1)
            speed_a = a.channels["speed"][near].min() * 3.6
            speed_b = b.channels["speed"][near].min() * 3.6
            self._detail(pg.ScatterPlotItem([ax[i]], [ay[i]], size=7, pen=None, brush=pg.mkBrush(240, 240, 240)))
            (_, _), (tx, ty) = self._across(i)
            item = pg.TextItem(html=(
                f"<span style='background-color: #000; font-size: 11pt;'>"
                f"<span style='color: rgb{COLOR_A}'>{speed_a:.0f}</span>"
                f"<span style='color: #888'> / </span>"
                f"<span style='color: rgb{COLOR_B}'>{speed_b:.0f}</span></span>"), anchor=(0.5, 0.5))
            item.setPos(tx, ty)
            item.setZValue(6)
            self._detail(item)
        # braking points: where each car first goes past BRAKE_ON, on its own line. hover or click
        # one: where, how fast, and how much earlier / later the other car brakes
        points = [braking_points(al.channels["brake"], i0, i1) for al in (a, b)]
        for k, (aligned, (gx, gy), color) in enumerate(((a, (ax, ay), COLOR_A), (b, (bx, by), COLOR_B))):
            if not points[k]:
                continue
            others = [float(grid[i]) for i in points[1 - k]]
            texts = [braking_text("AB"[k], self.laps[k].label, float(grid[i]), aligned.channels["speed"][i] * 3.6,
                                  "AB"[1 - k], nearest(float(grid[i]), others), self.laps[k].is_f1)
                     for i in points[k]]
            item = pg.ScatterPlotItem(gx[points[k]], gy[points[k]], symbol="t1", size=12, data=texts,
                                      pen=pg.mkPen("w", width=0.8), brush=pg.mkBrush(*color),
                                      hoverable=True, hoverSize=16, tip=lambda x, y, data: data)
            item.sigClicked.connect(lambda _item, spots, _ev: show_tip(spots[0].data()) if len(spots) else None)
            item.setZValue(7)
            self._detail(item)

    def _map_moved(self, plot, pos):
        if self.race_clock is not None or not plot.sceneBoundingRect().contains(pos):
            return
        point = plot.getViewBox().mapSceneToView(pos)
        gx, gy = self.map_xy
        lo, hi = self.view
        grid = self.aligned[0].grid
        inside = (grid >= lo) & (grid <= hi)  # only this view's points
        far = np.where(inside, (gx - point.x()) ** 2 + (gy - point.y()) ** 2, np.inf)
        self.show_at(float(grid[int(np.argmin(far))]))

    # ---------- the charts ----------

    def _charts(self):
        layout = ChartsView()
        self.plots = []
        self.cursors = ([], [])  # per car: one line in every chart
        grid = self.aligned[0].grid

        delta_plot = layout.addPlot(row=0, col=0, axisItems={"left": UnitAxis("left", "s"),
                                                              "bottom": UnitAxis("bottom", "m")})
        delta_plot.setFixedHeight(DELTA_HEIGHT)
        delta_plot.addLine(y=0, pen=pg.mkPen((120, 120, 120)))
        self.delta_total = delta_plot.plot(grid, self.delta, pen=pen((230, 230, 230), 1.5))
        self.delta_sector = delta_plot.plot([], [], pen=pen((240, 240, 240), 2))
        self.plots.append(delta_plot)

        any_f1 = any(lap.is_f1 for lap in self.laps)
        for row, (name, unit, channel, convert, car_channel) in enumerate(CHARTS, start=1):
            plot = layout.addPlot(row=row, col=0, axisItems={"left": UnitAxis("left", unit),
                                                             "bottom": UnitAxis("bottom", "m")})
            plot.setFixedHeight(CHART_HEIGHT)
            if row == 1:
                plot.addLegend(offset=(-10, 5))
            for lap, aligned, color, tag in zip(self.laps, self.aligned, (COLOR_A, COLOR_B), ("A", "B")):
                values = aligned.channels.get(channel)
                if values is None:
                    continue  # only what a source has: no F1 steering line
                legend = f"{tag}: {short(lap)}"
                if lap.is_f1 and channel in F1_DOT_CHANNELS | {"brake"}:
                    # the real samples, on the common x axis
                    d = aligned.sample_distance
                    v = convert(lap.channels[channel][aligned.sample_rows])
                    if channel == "brake":
                        plot.plot(*held(d, v), pen=pen(color), name=legend)
                    else:
                        plot.plot(d, v, pen=pen(color), name=legend, symbol="o", symbolSize=F1_DOT_SIZE,
                                  symbolBrush=pg.mkBrush(*color), symbolPen=None)
                else:
                    plot.plot(grid, convert(values), pen=pen(color), name=legend)
                if car_channel and car_channel in aligned.channels:
                    plot.plot(grid, convert(aligned.channels[car_channel]), pen=pen(color, 1, dashed=True))
            has_car = car_channel if any(car_channel in al.channels for al in self.aligned) else None
            has_f1_line = any(lap.is_f1 and channel in al.channels for lap, al in zip(self.laps, self.aligned))
            set_label(plot, name, chart_info(name, has_car, any_f1, has_f1_line))
            self.plots.append(plot)

        for plot in self.plots:
            plot.showGrid(x=False, y=True, alpha=0.25)  # horizontal lines: read a value across
            plot.setMouseEnabled(x=True, y=False)
            plot.getViewBox().setAutoVisible(y=True)  # y fits the data in view
            plot.getAxis("left").setWidth(LEFT_AXIS_WIDTH)
            if plot is not self.plots[0]:
                plot.setXLink(self.plots[0])
            for line in self.laps[0].key_sector_lines:
                plot.addItem(pg.InfiniteLine(pos=line * self.length, angle=90, pen=SECTOR_PEN))
            for aligned, color in zip(self.aligned, (COLOR_A, COLOR_B)):
                for event in aligned.events:
                    plot.addItem(pg.LinearRegionItem(
                        values=(event.distance - EVENT_HALF_WIDTH_M, event.distance + EVENT_HALF_WIDTH_M),
                        movable=False, brush=pg.mkBrush(*color, 70), pen=pg.mkPen(None),
                    ))
            for k in (0, 1):
                cursor = pg.InfiniteLine(angle=90, pen=SHARED_CURSOR)
                plot.addItem(cursor)
                self.cursors[k].append(cursor)
        # tall enough for every chart: the scroll area scrolls it
        layout.setMinimumHeight(DELTA_HEIGHT + CHART_HEIGHT * len(CHARTS) + 12 * (len(CHARTS) + 1))

        for tag, aligned, color in zip(("A", "B"), self.aligned, (COLOR_A, COLOR_B)):
            for event in aligned.events:
                near_end = event.distance > 0.8 * self.length
                text = pg.TextItem(f"{tag} stop {event.seconds:.1f} s", color=color,
                                   anchor=(1, 1) if near_end else (0, 1))
                text.setPos(event.distance + (-1 if near_end else 1) * EVENT_HALF_WIDTH_M, 0)
                self.plots[0].addItem(text)

        layout.scene().sigMouseMoved.connect(self._charts_moved)
        return layout

    def _charts_moved(self, pos):
        if self.race_clock is not None:
            return
        for plot in self.plots:
            if plot.sceneBoundingRect().contains(pos):
                self.show_at(plot.getViewBox().mapSceneToView(pos).x())
                return

    # ---------- the view: full lap or one sector ----------

    def set_view(self, index: int):
        """index 0: the full lap. 1, 2, ...: only that sector, its delta from 0"""
        self.end_race(show=False)
        lo, hi = (0.0, self.length) if index == 0 else (self.bounds[index - 1], self.bounds[index])
        self.view = (lo, hi)
        self.view_index = index
        grid = self.aligned[0].grid

        self.plots[0].setXRange(lo, hi, padding=0.005)
        for plot in self.plots:
            plot.enableAutoRange(axis="y")
        if index == 0:
            self.delta_total.setPen(pen((230, 230, 230), 1.5))
            self.delta_sector.setData([], [])
            set_label(self.plots[0], "delta",
                      "B - A at each distance: above 0, A is ahead\nshaded: a car stopped or went back there")
        else:
            i0, i1 = self.aligned[0].index_at(lo), self.aligned[0].index_at(hi)
            self.delta_total.setPen(pen((110, 110, 110), 1))
            self.delta_sector.setData(grid[i0:i1 + 1], self.delta[i0:i1 + 1] - self.delta[i0])
            set_label(self.plots[0], f"delta in S{index}",
                      "B - A, from 0 at the sector start: above 0, A is ahead\nfaint line: the lap total")

        self._draw_map()
        if index == 0:
            self.table.clearSelection()
        else:
            self.table.selectColumn(index - 1)
        self.show_at(lo)

    # ---------- showing positions ----------

    def show_at(self, distance: float):
        """mouse mode: both cars at the same distance, one white cursor"""
        distance = float(np.clip(distance, 0.0, self.length))
        self.show_positions(distance, distance)

    def show_positions(self, distance_a: float, distance_b: float):
        self.positions = [distance_a, distance_b]
        racing = self.race_clock is not None
        for k, distance in enumerate(self.positions):
            for cursor in self.cursors[k]:
                cursor.setPos(distance)
                cursor.setPen(pen((COLOR_A, COLOR_B)[k], 1.5, dotted=True) if racing else SHARED_CURSOR)
                cursor.setVisible(racing or k == 0)
        index = [al.index_at(d) for al, d in zip(self.aligned, self.positions)]
        for marker, (gx, gy), i in zip(self.markers, self.map_grid_xy, index):
            marker.setData([gx[i]], [gy[i]])
        for inputs, aligned, i in zip(self.inputs, self.aligned, index):
            ch = aligned.channels
            # None: the source doesn't have it (F1 steering, clutch): "no data", never 0
            inputs.show_values({name: (ch[name][i] if name in ch else None)
                                for name in ("steering", "throttle", "brake", "clutch", "gear", "speed")})
        a, b = self.aligned
        ia, ib = index
        speeds = f"speed A {a.channels['speed'][ia] * 3.6:5.1f}  B {b.channels['speed'][ib] * 3.6:5.1f} km/h"
        if racing:
            gap = distance_a - distance_b
            self.readout.setText(f"A {distance_a:6.0f} m   B {distance_b:6.0f} m   "
                                 f"{'A' if gap >= 0 else 'B'} ahead by {abs(gap):4.0f} m   {speeds}")
            self.race_label.setText(f"race {self.race_clock:6.2f} s")
        else:
            self.readout.setText(f"{a.grid[ia]:6.0f} m   delta {self.delta[ia]:+7.3f} s   {speeds}")
            self.race_label.setText("play: both cars leave the start of the view together")

    # ---------- the race: each car by its own time from the start of the view ----------

    def toggle_play(self):
        if self.playing:
            self.playing = False
            self.timer.stop()
            self.play_button.setText("Play")
            return
        if self.race_clock is None:
            # each car's own time when it passed the start of the view
            lo = self.view[0]
            self.race_start = [float(al.time[al.index_at(lo)]) for al in self.aligned]
            self.race_clock = 0.0
        self.last_tick = time.monotonic()
        self.playing = True
        self.play_button.setText("Pause")
        self.timer.start()

    def end_race(self, show: bool = True):
        """no race any more: back to the mouse, at the start of the view"""
        self.playing = False
        self.timer.stop()
        self.race_clock = None
        self.play_button.setText("Play")
        if show:
            self.show_at(self.view[0])

    def _tick(self):
        now = time.monotonic()
        rate = float(self.speed.currentText().rstrip("x"))
        self.race_clock += (now - self.last_tick) * rate
        self.last_tick = now
        self.race_positions()

    def race_positions(self):
        """where each car is race_clock seconds after it passed the start of the view"""
        hi = self.view[1]
        distances = [min(float(np.interp(start + self.race_clock, al.time, al.grid)), hi)
                     for start, al in zip(self.race_start, self.aligned)]
        self.show_positions(*distances)
        if all(d >= hi for d in distances):
            # both through the view: stays on screen, play again starts a new race
            self.playing = False
            self.timer.stop()
            self.play_button.setText("Play")
            self.race_label.setText(f"both through in {self.race_clock:.2f} s. play: race again")
            self.race_clock = None


def main():
    parser = argparse.ArgumentParser(description="compare two exported laps (A = me)")
    parser.add_argument("lap_a")
    parser.add_argument("lap_b")
    parser.add_argument("--step", type=float, default=align.STEP_M, help="grid spacing in m")
    parser.add_argument("--screenshot", help="render to this .png and quit (no window)")
    parser.add_argument("--tab", type=int, default=0, help="tab for --screenshot: 0 full lap, 1 = S1, ...")
    parser.add_argument("--cursor", type=float, default=None, help="cursor distance in m for --screenshot")
    parser.add_argument("--race", type=float, default=None,
                        help="for --screenshot: the race this many seconds after the start of the tab")
    args = parser.parse_args()

    pg.setConfigOptions(antialias=True, background=(17, 17, 17), foreground=(210, 210, 210))
    app = QtWidgets.QApplication(sys.argv)
    lap_a, lap_b = load(args.lap_a), load(args.lap_b)
    if same_lap(lap_a, lap_b):
        parser.error(f"both files are the same lap ({lap_a.label}): pick two different laps")
    window = Window(lap_a, lap_b, args.step)
    window.resize(1600, 1000)
    window.show()
    if args.screenshot:
        window.tab_bar.setCurrentIndex(args.tab)
        if args.cursor is not None:
            window.show_at(args.cursor)
        if args.race is not None:
            window.toggle_play()
            window.toggle_play()  # a race at its start, paused
            window.race_clock = args.race
            window.race_positions()
        app.processEvents()
        window.grab().save(args.screenshot)
        return
    sys.exit(app.exec())


if __name__ == "__main__":
    main()

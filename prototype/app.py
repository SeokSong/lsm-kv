"""the v1 comparison screen (md/PRODUCT.md), prototyped: two laps on one distance axis.

  .venv/bin/python app.py data/<session>-lap<a>.json data/<session>-lap<b>.json [--step 1.0]

lap A is "me": the delta is positive when A is ahead.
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
from lap import Lap, load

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
DISTANCE_TICK_M = 100.0
DISTANCE_LABEL_M = 500.0
SECTOR_LINE_HALF_M = 22.0  # half the length of a start / end line drawn across the track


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
    ("steering", "deg", "steering", np.degrees, None),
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

        # the wheel: a ring and a spoke turned by the steering angle (positive = left in iRacing)
        size = min(self.height() - 40, 100)
        cx, cy = 10 + size / 2, 28 + size / 2
        p.setPen(QtGui.QPen(QtGui.QColor(200, 200, 200), 6))
        p.drawEllipse(QtCore.QPointF(cx, cy), size / 2 - 4, size / 2 - 4)
        p.save()
        p.translate(cx, cy)
        p.rotate(-math.degrees(self.values["steering"]))
        p.setPen(QtGui.QPen(self.color, 5))
        p.drawLine(QtCore.QPointF(0, 0), QtCore.QPointF(0, -(size / 2 - 4)))
        p.restore()
        p.setPen(QtGui.QColor(200, 200, 200))
        p.drawText(QtCore.QRectF(cx - 40, cy + size / 2, 80, 16), QtCore.Qt.AlignmentFlag.AlignCenter,
                   f"{math.degrees(self.values['steering']):+.0f} deg")

        # bars: throttle, brake, clutch, 0..1
        x0 = 20 + size
        for i, (name, color) in enumerate([("throttle", (60, 200, 90)), ("brake", (230, 60, 60)),
                                           ("clutch", (90, 140, 255))]):
            x = x0 + i * 26
            value = float(np.clip(self.values[name], 0.0, 1.0))
            p.setPen(QtGui.QColor(90, 90, 90))
            p.setBrush(QtCore.Qt.BrushStyle.NoBrush)
            p.drawRect(QtCore.QRectF(x, 28, 18, size))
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
    return f"lap {lap.number}"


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


class Window(QtWidgets.QMainWindow):
    def __init__(self, lap_a: Lap, lap_b: Lap, step_m: float):
        super().__init__()
        self.laps = (lap_a, lap_b)
        self.aligned = (align.align(lap_a, step_m), align.align(lap_b, step_m))
        self.delta = align.delta(*self.aligned)
        self.length = lap_a.track_length_m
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
        split.addWidget(self._charts(), 3)

        self.setCentralWidget(central)
        self.setStyleSheet("QMainWindow, QWidget { background: #111; color: #ddd; }"
                           " QTableWidget { gridline-color: #333; } QHeaderView::section { background: #222; color: #bbb; }"
                           " QTabBar::tab { background: #222; color: #bbb; padding: 6px 22px; }"
                           " QTabBar::tab:selected { background: #3a3a3a; color: #fff; }"
                           " QPushButton { background: #2a2a2a; border: 1px solid #444; padding: 4px 10px; }")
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
        a = self.laps[0]
        self.origin = (float(a.position["lat"][0]), float(a.position["lon"][0]))
        # every row of each lap, for drawing: x, y, distance
        self.map_raw = []
        for lap in self.laps:
            x, y = align.to_xy(lap.position["lat"], lap.position["lon"], *self.origin)
            self.map_raw.append((x, y, lap.channels["lap_dist_pct"] * self.length))
        # on the grid, for the markers and the details
        self.map_grid_xy = [align.to_xy(al.position["lat"], al.position["lon"], *self.origin)
                            for al in self.aligned]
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
        """a short line across the track at grid point i (lap A's line), and a point beside it"""
        gx, gy = self.map_grid_xy[0]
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
        for k, (x, y, d) in enumerate(self.map_raw):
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
            self.map_plot.setTitle("map: full lap (every row: stops and spins included)")
        else:
            self._sector_details(i0, i1)
            self.map_plot.setTitle(f"map: S{self.view_index}.  speed at each corner (A / B, km/h),"
                                   f"  ▲ braking points, ticks every {DISTANCE_TICK_M:.0f} m")

        # stops and spins in view
        for aligned, (gx, gy), color in zip(self.aligned, self.map_grid_xy, (COLOR_A, COLOR_B)):
            for event in aligned.events:
                if lo <= event.distance <= hi:
                    i = aligned.index_at(event.distance)
                    self._detail(pg.ScatterPlotItem([gx[i]], [gy[i]], size=18, pen=pen(color, 2), brush=None))

        # fit the view: only what's in it
        xs = np.concatenate([x[(d >= lo) & (d <= hi)] for x, _, d in self.map_raw])
        ys = np.concatenate([y[(d >= lo) & (d <= hi)] for _, y, d in self.map_raw])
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
        # braking points: where each car first goes past BRAKE_ON, on its own line
        for aligned, (gx, gy), color in ((a, (ax, ay), COLOR_A), (b, (bx, by), COLOR_B)):
            points = braking_points(aligned.channels["brake"], i0, i1)
            if points:
                self._detail(pg.ScatterPlotItem(gx[points], gy[points], symbol="t1", size=12,
                                                pen=pg.mkPen("w", width=0.8), brush=pg.mkBrush(*color)))

    def _map_moved(self, plot, pos):
        if self.race_clock is not None or not plot.sceneBoundingRect().contains(pos):
            return
        point = plot.getViewBox().mapSceneToView(pos)
        gx, gy = self.map_grid_xy[0]
        lo, hi = self.view
        grid = self.aligned[0].grid
        inside = (grid >= lo) & (grid <= hi)  # only this view's points
        far = np.where(inside, (gx - point.x()) ** 2 + (gy - point.y()) ** 2, np.inf)
        self.show_at(float(grid[int(np.argmin(far))]))

    # ---------- the charts ----------

    def _charts(self):
        layout = pg.GraphicsLayoutWidget()
        self.plots = []
        self.cursors = ([], [])  # per car: one line in every chart
        grid = self.aligned[0].grid

        delta_plot = layout.addPlot(row=0, col=0)
        delta_plot.setLabel("left", "delta", units="s")
        delta_plot.addLine(y=0, pen=pg.mkPen((120, 120, 120)))
        self.delta_total = delta_plot.plot(grid, self.delta, pen=pen((230, 230, 230), 1.5))
        self.delta_sector = delta_plot.plot([], [], pen=pen((240, 240, 240), 2))
        self.plots.append(delta_plot)

        for row, (name, unit, channel, convert, car_channel) in enumerate(CHARTS, start=1):
            plot = layout.addPlot(row=row, col=0)
            plot.setLabel("left", name, units=unit)
            if row == 1:
                plot.addLegend(offset=(-10, 5))
            for lap, aligned, color, tag in zip(self.laps, self.aligned, (COLOR_A, COLOR_B), ("A", "B")):
                values = aligned.channels.get(channel)
                if values is None:
                    continue
                plot.plot(grid, convert(values), pen=pen(color), name=f"{tag}: {short(lap)}")
                if car_channel and car_channel in aligned.channels:
                    plot.plot(grid, convert(aligned.channels[car_channel]), pen=pen(color, 1, dashed=True))
            if car_channel:
                plot.setTitle(f"{name}: solid = your pedal, dashed = what the car got")
            self.plots.append(plot)

        for plot in self.plots:
            plot.showGrid(x=True, y=True, alpha=0.15)
            plot.setMouseEnabled(x=True, y=False)
            plot.getViewBox().setAutoVisible(y=True)  # y fits the data in view
            plot.getAxis("bottom").enableAutoSIPrefix(False)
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
        self.plots[-1].setLabel("bottom", "distance", units="m")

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
            self.plots[0].setTitle("delta B - A (above 0: A ahead). shaded: a car stopped or went back")
        else:
            i0, i1 = self.aligned[0].index_at(lo), self.aligned[0].index_at(hi)
            self.delta_total.setPen(pen((110, 110, 110), 1))
            self.delta_sector.setData(grid[i0:i1 + 1], self.delta[i0:i1 + 1] - self.delta[i0])
            self.plots[0].setTitle(f"delta in S{index}: solid from 0 at the sector start, faint = lap total")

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
            inputs.show_values({
                "steering": ch["steering"][i], "throttle": ch["throttle"][i], "brake": ch["brake"][i],
                "clutch": ch["clutch"][i], "gear": ch["gear"][i], "speed": ch["speed"][i],
            })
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
    window = Window(load(args.lap_a), load(args.lap_b), args.step)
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

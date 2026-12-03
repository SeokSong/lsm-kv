"""the v1 comparison screen (md/PRODUCT.md), prototyped: two laps on one distance axis.

  .venv/bin/python app.py data/<session>-lap<a>.json data/<session>-lap<b>.json [--step 1.0]

lap A is "me": the delta is positive when A is ahead. move the mouse over the charts or the map:
one dotted cursor across every chart, both cars on the map, the inputs at that point.
throwaway (md-notes/lap-compare-decisions.md): the real screen is Tauri + uPlot.
"""
import argparse
import math
import sys

import numpy as np
import pyqtgraph as pg
from PyQt6 import QtCore, QtGui, QtWidgets

import align
from lap import Lap, load

COLOR_A = (66, 135, 245)
COLOR_B = (245, 140, 50)
CURSOR_PEN = pg.mkPen((220, 220, 220), width=1, style=QtCore.Qt.PenStyle.DotLine)
SECTOR_PEN = pg.mkPen((110, 110, 110), width=1, style=QtCore.Qt.PenStyle.DashLine)
# half the width of an event's shaded band, m
EVENT_HALF_WIDTH_M = 8.0


def pen(color, width=1.5, dashed=False):
    style = QtCore.Qt.PenStyle.DashLine if dashed else QtCore.Qt.PenStyle.SolidLine
    return pg.mkPen(color, width=width, style=style)


# ---------- the charts: (title, unit, how to get the A / B series, the "car" series) ----------


def km_h(values):
    return values * 3.6


def percent(values):
    return values * 100.0


def degrees(values):
    return np.degrees(values)


# name, axis label, channel, convert, the channel for what the car got (drawn dashed) or None
CHARTS = [
    ("speed", "km/h", "speed", km_h, None),
    ("throttle", "%", "throttle", percent, "throttle_car"),
    ("brake", "%", "brake", percent, "brake_car"),
    ("gear", "", "gear", lambda v: v, None),
    ("rpm", "rpm", "rpm", lambda v: v, None),
    ("steering", "deg", "steering", degrees, None),
]


class Inputs(QtWidgets.QWidget):
    """one car's inputs at the cursor: wheel angle, throttle / brake / clutch bars, gear, speed"""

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
        angle = -math.degrees(self.values["steering"])
        p.save()
        p.translate(cx, cy)
        p.rotate(angle)
        p.setPen(QtGui.QPen(self.color, 5))
        p.drawLine(QtCore.QPointF(0, 0), QtCore.QPointF(0, -(size / 2 - 4)))
        p.restore()
        p.setPen(QtGui.QColor(200, 200, 200))
        p.drawText(QtCore.QRectF(cx - 40, cy + size / 2, 80, 16), QtCore.Qt.AlignmentFlag.AlignCenter,
                   f"{math.degrees(self.values['steering']):+.0f} deg")

        # bars: throttle, brake, clutch, 0..1
        x0 = 20 + size
        bar_h = size
        for i, (name, color) in enumerate([("throttle", (60, 200, 90)), ("brake", (230, 60, 60)),
                                           ("clutch", (90, 140, 255))]):
            x = x0 + i * 26
            value = float(np.clip(self.values[name], 0.0, 1.0))
            p.setPen(QtGui.QColor(90, 90, 90))
            p.setBrush(QtCore.Qt.BrushStyle.NoBrush)
            p.drawRect(QtCore.QRectF(x, 28, 18, bar_h))
            p.setPen(QtCore.Qt.PenStyle.NoPen)
            p.setBrush(QtGui.QColor(*color))
            p.drawRect(QtCore.QRectF(x, 28 + bar_h * (1 - value), 18, bar_h * value))
            p.setPen(QtGui.QColor(170, 170, 170))
            p.drawText(QtCore.QRectF(x - 4, 30 + bar_h, 26, 14), QtCore.Qt.AlignmentFlag.AlignCenter, name[0].upper())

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


class Window(QtWidgets.QMainWindow):
    def __init__(self, lap_a: Lap, lap_b: Lap, step_m: float):
        super().__init__()
        self.laps = (lap_a, lap_b)
        self.aligned = (align.align(lap_a, step_m), align.align(lap_b, step_m))
        self.delta = align.delta(*self.aligned)
        self.length = lap_a.track_length_m
        self.setWindowTitle(f"Lap comparison: {lap_a.label} vs {lap_b.label}")

        central = QtWidgets.QWidget()
        outer = QtWidgets.QVBoxLayout(central)
        outer.setContentsMargins(6, 6, 6, 6)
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
        left.addWidget(self._sector_table())
        self.readout = QtWidgets.QLabel()
        self.readout.setStyleSheet("color: #ddd; font-family: Menlo, monospace;")
        left.addWidget(self.readout)
        split.addLayout(left, 2)
        split.addWidget(self._charts(), 3)

        self.setCentralWidget(central)
        self.setStyleSheet("QMainWindow, QWidget { background: #111; color: #ddd; }"
                           " QTableWidget { gridline-color: #333; } QHeaderView::section { background: #222; color: #bbb; }")
        self.set_cursor(0.0)

    # ---------- header and sector table ----------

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
        plot.setTitle("map (every row: stops and spins included)")
        a = self.laps[0]
        self.origin = (float(a.position["lat"][0]), float(a.position["lon"][0]))
        self.map_grid_xy = []
        self.markers = []
        # B first and thin, A on top: where the lines differ both show
        for lap, color, width in zip(reversed(self.laps), (COLOR_B, COLOR_A), (1.2, 2.2)):
            x, y = align.to_xy(lap.position["lat"], lap.position["lon"], *self.origin)
            plot.plot(x, y, pen=pen(color, width))
        for lap, aligned, color in zip(self.laps, self.aligned, (COLOR_A, COLOR_B)):
            gx, gy = align.to_xy(aligned.position["lat"], aligned.position["lon"], *self.origin)
            self.map_grid_xy.append((gx, gy))
            for event in aligned.events:
                i = aligned.index_at(event.distance)
                plot.addItem(pg.ScatterPlotItem([gx[i]], [gy[i]], size=16, pen=pen(color, 2), brush=None))
            marker = pg.ScatterPlotItem(size=13, pen=pg.mkPen("w", width=1.5), brush=pg.mkBrush(*color))
            plot.addItem(marker)
            self.markers.append(marker)
        plot.scene().sigMouseMoved.connect(lambda pos: self._map_moved(plot, pos))
        return plot

    def _map_moved(self, plot, pos):
        if not plot.sceneBoundingRect().contains(pos):
            return
        point = plot.getViewBox().mapSceneToView(pos)
        gx, gy = self.map_grid_xy[0]
        i = int(np.argmin((gx - point.x()) ** 2 + (gy - point.y()) ** 2))
        self.set_cursor(float(self.aligned[0].grid[i]))

    # ---------- the charts ----------

    def _charts(self):
        layout = pg.GraphicsLayoutWidget()
        self.plots = []
        self.cursors = []
        grid = self.aligned[0].grid

        delta_plot = layout.addPlot(row=0, col=0)
        delta_plot.setLabel("left", "delta", units="s")
        delta_plot.addLine(y=0, pen=pg.mkPen((120, 120, 120)))
        delta_plot.plot(grid, self.delta, pen=pen((230, 230, 230), 1.5))
        delta_plot.setTitle("delta B - A (above 0: A ahead). shaded: a car stopped or went back")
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
            plot.getAxis("bottom").enableAutoSIPrefix(False)
            if plot is not self.plots[0]:
                plot.setXLink(self.plots[0])
            for line in self.laps[0].key_sector_lines:
                plot.addItem(pg.InfiniteLine(pos=line * self.length, angle=90, pen=SECTOR_PEN))
            for aligned, color in zip(self.aligned, (COLOR_A, COLOR_B)):
                for event in aligned.events:
                    band = pg.LinearRegionItem(
                        values=(event.distance - EVENT_HALF_WIDTH_M, event.distance + EVENT_HALF_WIDTH_M),
                        movable=False, brush=pg.mkBrush(*color, 70), pen=pg.mkPen(None),
                    )
                    plot.addItem(band)
            cursor = pg.InfiniteLine(angle=90, pen=CURSOR_PEN)
            plot.addItem(cursor)
            self.cursors.append(cursor)
        self.plots[-1].setLabel("bottom", "distance", units="m")
        self.plots[0].setXRange(0, self.length, padding=0)

        # event labels on the delta chart
        for tag, aligned, color in zip(("A", "B"), self.aligned, (COLOR_A, COLOR_B)):
            for event in aligned.events:
                near_end = event.distance > 0.8 * self.length
                text = pg.TextItem(f"{tag} stop {event.seconds:.1f} s", color=color,
                                   anchor=(1, 1) if near_end else (0, 1))
                side = -1 if near_end else 1
                text.setPos(event.distance + side * EVENT_HALF_WIDTH_M, 0)
                self.plots[0].addItem(text)
        for i, line in enumerate(self.laps[0].key_sector_lines):
            text = pg.TextItem(f"S{i + 2}", color=(150, 150, 150), anchor=(0, 0))
            text.setPos(line * self.length, float(np.max(self.delta)))
            self.plots[0].addItem(text)

        layout.scene().sigMouseMoved.connect(self._charts_moved)
        return layout

    def _charts_moved(self, pos):
        for plot in self.plots:
            if plot.sceneBoundingRect().contains(pos):
                self.set_cursor(plot.getViewBox().mapSceneToView(pos).x())
                return

    # ---------- the cursor ----------

    def set_cursor(self, distance: float):
        distance = float(np.clip(distance, 0.0, self.length))
        for cursor in self.cursors:
            cursor.setPos(distance)
        a, b = self.aligned
        i = a.index_at(distance)
        for marker, (gx, gy) in zip(self.markers, self.map_grid_xy):
            marker.setData([gx[i]], [gy[i]])
        for inputs, aligned in zip(self.inputs, self.aligned):
            ch = aligned.channels
            inputs.show_values({
                "steering": ch["steering"][i], "throttle": ch["throttle"][i], "brake": ch["brake"][i],
                "clutch": ch["clutch"][i], "gear": ch["gear"][i], "speed": ch["speed"][i],
            })
        self.readout.setText(
            f"{a.grid[i]:7.0f} m   delta {self.delta[i]:+7.3f} s   "
            f"speed A {a.channels['speed'][i] * 3.6:5.1f}  B {b.channels['speed'][i] * 3.6:5.1f} km/h"
        )


def main():
    parser = argparse.ArgumentParser(description="compare two exported laps (A = me)")
    parser.add_argument("lap_a")
    parser.add_argument("lap_b")
    parser.add_argument("--step", type=float, default=align.STEP_M, help="grid spacing in m")
    parser.add_argument("--screenshot", help="render to this .png and quit (no window)")
    parser.add_argument("--cursor", type=float, default=0.0, help="cursor distance in m for --screenshot")
    args = parser.parse_args()

    pg.setConfigOptions(antialias=True, background=(17, 17, 17), foreground=(210, 210, 210))
    app = QtWidgets.QApplication(sys.argv)
    window = Window(load(args.lap_a), load(args.lap_b), args.step)
    window.resize(1600, 1000)
    if args.screenshot:
        window.show()
        window.set_cursor(args.cursor)
        app.processEvents()
        window.grab().save(args.screenshot)
        return
    window.show()
    sys.exit(app.exec())


if __name__ == "__main__":
    main()

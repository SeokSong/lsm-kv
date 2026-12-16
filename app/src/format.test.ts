// written by Claude: what the screens show for a number
import { describe, expect, it } from "vitest";

import {
  ago,
  bytes,
  cleanLaps,
  dateTime,
  delta,
  deltaClass,
  downloadText,
  drivingTime,
  errorText,
  lapTime,
  outlinePath,
} from "./format";
import type { LapRow } from "./types";

describe("lapTime", () => {
  it("is minutes and seconds to the ms", () => {
    expect(lapTime(106.168)).toBe("1:46.168");
    expect(lapTime(127.929)).toBe("2:07.929");
    expect(lapTime(9.5)).toBe("0:09.500");
  });
  it("rounds up into the next minute", () => {
    expect(lapTime(59.9996)).toBe("1:00.000");
  });
  it("is a dash when there's no time", () => {
    expect(lapTime(null)).toBe("-");
    expect(lapTime(undefined)).toBe("-");
    expect(lapTime(Number.NaN)).toBe("-");
  });
});

describe("delta", () => {
  it("has a sign", () => {
    expect(delta(0.4224)).toBe("+0.422");
    expect(delta(-0.008)).toBe("-0.008");
    expect(delta(5.1, 1)).toBe("+5.1");
  });
  it("never shows -0.000", () => {
    expect(delta(-0.0001)).toBe("0.000");
    expect(delta(0)).toBe("0.000");
  });
  it("colors: red slower, blue faster, grey even", () => {
    expect(deltaClass(0.422)).toBe("slower");
    expect(deltaClass(-0.008)).toBe("faster");
    expect(deltaClass(0.0004)).toBe("even");
    expect(deltaClass(-0.0004)).toBe("even");
    expect(deltaClass(0.0005)).toBe("slower");
  });
});

describe("drivingTime", () => {
  it("is hours and minutes", () => {
    expect(drivingTime(3900)).toBe("1h 05m");
    expect(drivingTime(600)).toBe("10m");
    expect(drivingTime(59.9)).toBe("59s");
    expect(drivingTime(36000)).toBe("10h 00m");
  });
});

describe("ago", () => {
  const now = 1_800_000_000;
  const day = 86400;
  it("counts days, then months, then years", () => {
    expect(ago(now - 3600, now)).toBe("today");
    expect(ago(now - day, now)).toBe("yesterday");
    expect(ago(now - 5 * day, now)).toBe("5 days ago");
    expect(ago(now - 31 * day, now)).toBe("1 month ago");
    expect(ago(now - 70 * day, now)).toBe("2 months ago");
    expect(ago(now - 400 * day, now)).toBe("1 year ago");
    expect(ago(now - 800 * day, now)).toBe("2 years ago");
  });
});

describe("dateTime", () => {
  it("is the local date and time", () => {
    const unix = new Date(2026, 10, 16, 14, 51, 59).getTime() / 1000;
    expect(dateTime(unix)).toBe("2026-11-16 14:51");
  });
});

describe("bytes", () => {
  it("picks the unit", () => {
    expect(bytes(512)).toBe("512 B");
    expect(bytes(12_300)).toBe("12.3 kB");
    expect(bytes(1_234_567)).toBe("1.2 MB");
    expect(bytes(2_500_000_000)).toBe("2.5 GB");
  });
});

describe("downloadText", () => {
  it("says where a download is", () => {
    expect(downloadText({ state: "downloading", done: 2, of: 5 })).toBe("downloading 2 / 5");
    expect(downloadText({ state: "importing" })).toBe("loading into the database");
    expect(downloadText({ state: "done", laps: 24 })).toBe("ready, 24 laps");
    expect(downloadText({ state: "failed", message: "no network" })).toBe("failed: no network");
  });
});

describe("cleanLaps", () => {
  const lap = (number: number, complete: boolean, pit_lap: boolean, lap_time: number | null): LapRow => ({
    number,
    complete,
    pit_lap,
    lap_time,
    sector_times: null,
  });
  it("keeps finished, timed laps away from the pits", () => {
    const laps = [lap(0, false, true, null), lap(1, true, false, 128.1), lap(2, true, true, 140), lap(3, false, false, 90), lap(4, true, false, null)];
    expect(cleanLaps(laps).map((l) => l.number)).toEqual([1]);
  });
});

describe("errorText", () => {
  it("is the command's message", () => {
    expect(errorText({ message: "pick two different laps" })).toBe("pick two different laps");
    expect(errorText("plain")).toBe("plain");
  });
});

describe("outlinePath", () => {
  it("fits the shape in the box, north up, not stretched", () => {
    // a 100 m wide, 50 m tall rectangle in a 104 box with 2 padding: 1 px per meter
    const path = outlinePath(
      [
        [0, 0],
        [100, 0],
        [100, 50],
        [0, 50],
      ],
      104,
    );
    // centered vertically: (100 - 50) / 2 = 25 px above and below
    expect(path).toBe("M2 77 L102 77 L102 27 L2 27 Z");
  });
  it("is empty with nothing to draw", () => {
    expect(outlinePath([], 40)).toBe("");
    expect(outlinePath([[1, 1]], 40)).toBe("");
  });
});

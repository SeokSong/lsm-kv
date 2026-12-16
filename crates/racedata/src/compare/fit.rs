// lays an F1 line (OpenF1 x / y) onto a sim line (lat / lon), so a sim lap and an F1 lap share
// one map: the transition layer between the two coordinate systems. approximate on purpose:
//
//   1. pair the points by grid index (the same lap fraction) and find the turn + shift that
//      puts the F1 line closest to the sim line (least squares, the closed form for 2D)
//   2. rounds of: pair each F1 point with the nearest point on the sim line close by, fit again
//      on the 80 % that agree best (real line differences stay out of the fit), until it settles
//      (lap fractions differ by ~18 m along the track: OpenF1's comes from speed x time)
//
// it also says where each point really is along the fixed line (`along`): the F1 lap is then
// put back on the grid by that, not by its own lap fraction (Aligned::moved)
//
// no scaling: both lines are in meters already (OpenF1 x 0.1). measured on Spa: the best scale
// was 0.999, a rotation of 2 degrees, the lines ~2 m apart after the fit. a free scale could
// shrink a line to hide a real difference in where the cars drove
use serde::Serialize;

// rounds of nearest-point pairing after the first fit, at most. it stops sooner once a round
// improves the fit by less than FIT_SETTLED_M
pub const FIT_ROUNDS: usize = 50;
pub const FIT_SETTLED_M: f64 = 0.001;
// each round fits on this share of the points, the ones closest to the other line. where the
// cars really drove different lines (a wider entry, a cut chicane) would otherwise pull the
// whole line over and hide the difference
pub const FIT_KEEP: f64 = 0.8;
// how far along the track to look for the nearest point, each way, m
pub const FIT_WINDOW_M: f64 = 150.0;

// how the line was moved, and how well it fits
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapFit {
    // counterclockwise, degrees
    pub rotation_deg: f64,
    // the line was flipped first (another source's y pointing the other way)
    pub mirrored: bool,
    // m, added after the rotation
    pub shift_x: f64,
    pub shift_y: f64,
    // after the fit: each moved point to its nearest point on the fixed line, root mean square, m
    pub rms_m: f64,
}

// the moved line, a point per grid point, m. along: for each point, how far along the fixed line
// its nearest point is, m from the fixed line's start. not wrapped: a point just before the start
// can be below 0, one past the end above the length
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub fit: MapFit,
    pub along: Vec<f64>,
}

// a turn + shift: (x, y) -> (cos x - sin y + shift_x, sin x + cos y + shift_y), after an
// optional flip of y
#[derive(Debug, Clone, Copy)]
struct Rigid {
    cos: f64,
    sin: f64,
    shift_x: f64,
    shift_y: f64,
    mirrored: bool,
}

impl Rigid {
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let y: f64 = if self.mirrored { -y } else { y };
        (
            self.cos * x - self.sin * y + self.shift_x,
            self.sin * x + self.cos * y + self.shift_y,
        )
    }
}

// the turn + shift that best lays the moving points onto their partners (pairs[i] is the fixed
// point for moving point i)
fn best_rigid(fixed: &[(f64, f64)], moving: &[(f64, f64)], mirrored: bool) -> Rigid {
    let n: f64 = moving.len() as f64;
    let moving: Vec<(f64, f64)> = moving
        .iter()
        .map(|(x, y)| (*x, if mirrored { -*y } else { *y }))
        .collect();
    let mean = |points: &[(f64, f64)]| -> (f64, f64) {
        let (sx, sy) = points
            .iter()
            .fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
        (sx / n, sy / n)
    };
    let (fx, fy) = mean(fixed);
    let (mx, my) = mean(&moving);
    // the angle of sum(conj(moving) x fixed), both centered: the best rotation
    let (mut re, mut im): (f64, f64) = (0.0, 0.0);
    for ((px, py), (qx, qy)) in fixed.iter().zip(&moving) {
        let (px, py, qx, qy) = (px - fx, py - fy, qx - mx, qy - my);
        re += qx * px + qy * py;
        im += qx * py - qy * px;
    }
    let length: f64 = re.hypot(im);
    let (cos, sin) = if length == 0.0 {
        (1.0, 0.0)
    } else {
        (re / length, im / length)
    };
    Rigid {
        cos,
        sin,
        shift_x: fx - (cos * mx - sin * my),
        shift_y: fy - (sin * mx + cos * my),
        mirrored,
    }
}

// the nearest point on the fixed line, and where it is along it, in points from the start
// (2.5: halfway from point 2 to point 3)
#[derive(Debug, Clone, Copy)]
struct Nearest {
    point: (f64, f64),
    along: f64,
}

// for each point: the nearest point on the fixed line (between its points, not only at them),
// looking within `window` points of its own index. a lap is a loop: the search wraps around
// the line, the last point joins the first
fn nearest_on_line(fixed: &[(f64, f64)], moved: &[(f64, f64)], window: usize) -> Vec<Nearest> {
    let n: usize = fixed.len();
    let window: usize = window.min(n / 2);
    moved
        .iter()
        .enumerate()
        .map(|(i, (x, y))| {
            let mut best: Nearest = Nearest {
                point: fixed[i % n],
                along: i as f64,
            };
            let mut best_d: f64 = f64::INFINITY;
            for k in 0..=2 * window {
                // unwrapped: below 0 before the start, n and up past the end
                let unwrapped: isize = i as isize + k as isize - window as isize;
                let j: usize = unwrapped.rem_euclid(n as isize) as usize;
                let (ax, ay) = fixed[j];
                let (bx, by) = fixed[(j + 1) % n];
                let (dx, dy) = (bx - ax, by - ay);
                let length2: f64 = dx * dx + dy * dy;
                // how far along a -> b the closest point is, 0..1
                let t: f64 = if length2 == 0.0 {
                    0.0
                } else {
                    (((x - ax) * dx + (y - ay) * dy) / length2).clamp(0.0, 1.0)
                };
                let point: (f64, f64) = (ax + t * dx, ay + t * dy);
                let d: f64 = (point.0 - x).powi(2) + (point.1 - y).powi(2);
                if d < best_d {
                    best_d = d;
                    best = Nearest {
                        point,
                        along: unwrapped as f64 + t,
                    };
                }
            }
            best
        })
        .collect()
}

fn points(nearest: &[Nearest]) -> Vec<(f64, f64)> {
    nearest.iter().map(|n| n.point).collect()
}

// indexes of the share of points closest to their partners
fn closest(partners: &[(f64, f64)], moved: &[(f64, f64)], share: f64) -> Vec<usize> {
    let mut order: Vec<(f64, usize)> = moved
        .iter()
        .zip(partners)
        .enumerate()
        .map(|(i, ((x, y), (px, py)))| ((px - x).powi(2) + (py - y).powi(2), i))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let count: usize = ((moved.len() as f64 * share).ceil() as usize).clamp(1, moved.len());
    order[..count].iter().map(|(_, i)| *i).collect()
}

fn rms(partners: &[(f64, f64)], moved: &[(f64, f64)]) -> f64 {
    let sum: f64 = moved
        .iter()
        .zip(partners)
        .map(|((x, y), (px, py))| (px - x).powi(2) + (py - y).powi(2))
        .sum();
    (sum / moved.len() as f64).sqrt()
}

// moves the line (x, y) onto the fixed line (fixed_x, fixed_y), both a point per grid point, m.
// None when either is empty or they differ in length
pub fn fit_onto(
    fixed_x: &[f64],
    fixed_y: &[f64],
    x: &[f64],
    y: &[f64],
    step_m: f64,
) -> Option<Fitted> {
    if x.is_empty() || x.len() != fixed_x.len() {
        return None;
    }
    let fixed: Vec<(f64, f64)> = fixed_x
        .iter()
        .copied()
        .zip(fixed_y.iter().copied())
        .collect();
    let moving: Vec<(f64, f64)> = x.iter().copied().zip(y.iter().copied()).collect();
    let window: usize = (FIT_WINDOW_M / step_m).round() as usize;
    let moved_by = |rigid: &Rigid| -> Vec<(f64, f64)> {
        moving.iter().map(|(x, y)| rigid.apply(*x, *y)).collect()
    };

    // straight or flipped: whichever lies closer, paired by index
    let mut rigid: Rigid = [false, true]
        .iter()
        .map(|mirrored| best_rigid(&fixed, &moving, *mirrored))
        .min_by(|a, b| rms(&fixed, &moved_by(a)).total_cmp(&rms(&fixed, &moved_by(b))))
        .expect("two candidates");

    let mut last_rms: f64 = f64::INFINITY;
    for _ in 0..FIT_ROUNDS {
        let moved: Vec<(f64, f64)> = moved_by(&rigid);
        let partners: Vec<(f64, f64)> = points(&nearest_on_line(&fixed, &moved, window));
        let now: f64 = rms(&partners, &moved);
        if last_rms - now < FIT_SETTLED_M {
            break;
        }
        last_rms = now;
        let keep: Vec<usize> = closest(&partners, &moved, FIT_KEEP);
        let kept_partners: Vec<(f64, f64)> = keep.iter().map(|i| partners[*i]).collect();
        let kept_moving: Vec<(f64, f64)> = keep.iter().map(|i| moving[*i]).collect();
        rigid = best_rigid(&kept_partners, &kept_moving, rigid.mirrored);
    }

    let moved: Vec<(f64, f64)> = moved_by(&rigid);
    let nearest: Vec<Nearest> = nearest_on_line(&fixed, &moved, window);
    let partners: Vec<(f64, f64)> = points(&nearest);
    let fit: MapFit = MapFit {
        rotation_deg: rigid.sin.atan2(rigid.cos).to_degrees(),
        mirrored: rigid.mirrored,
        shift_x: rigid.shift_x,
        shift_y: rigid.shift_y,
        rms_m: rms(&partners, &moved),
    };
    let (x, y): (Vec<f64>, Vec<f64>) = moved.into_iter().unzip();
    Some(Fitted {
        x,
        y,
        fit,
        along: nearest.iter().map(|n| n.along * step_m).collect(),
    })
}

#[cfg(test)]
mod tests;

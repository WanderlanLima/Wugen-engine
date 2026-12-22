//! What fighters do to the picture alone: `Zoom` (MUGEN 1.1 / Ikemen GO: the
//! camera closes in on a super, an intro, a win) and `EnvColor` (the screen
//! in one colour). Nothing in the fight reads them, so they are not in any
//! checksum and show online too, where the server's engine ignores them.

/// `Zoom`, as Ikemen GO's `system.go` eases it in every frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// Ticks left (the controller runs again every tick to hold it).
    pub time: i32,
    pub scale: f32,
    pub pos: [f32; 2],
    pub lag: f32,
    pub camera_bound: bool,
    pub stage_bound: bool,
    /// Where the eased view is now.
    eased: [f32; 2],
    draw_scale: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            time: 0,
            scale: 1.0,
            pos: [0.0, 0.0],
            lag: 0.0,
            camera_bound: true,
            stage_bound: true,
            eased: [0.0, 0.0],
            draw_scale: 1.0,
        }
    }
}

/// `EnvColor`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnvColor {
    pub time: i32,
    pub rgb: [u8; 3],
    /// Behind the fighters (else it hides them too).
    pub under: bool,
}

/// The camera to draw with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Zoom {
    /// Before the states run: a tick less.
    pub(crate) fn begin(&mut self) {
        if self.time > 0 {
            self.time -= 1;
            self.camera_bound = true;
            self.stage_bound = true;
        }
    }

    /// After the camera moved: ease toward the zoom asked for.
    pub(crate) fn ease(&mut self, cam: f32) {
        if self.time <= 0 {
            *self = Self {
                draw_scale: cam,
                ..Self::default()
            };
            return;
        }
        let want = self.scale * cam;
        let lag = self.lag.clamp(0.0, 0.99);
        for k in 0..2 {
            let to = if k == 0 {
                self.scale * self.pos[0]
            } else {
                self.pos[1]
            };
            self.eased[k] += (to - self.eased[k]) * (1.0 - lag);
        }
        let d = self.draw_scale;
        self.draw_scale = d / (d + (want - d) * lag) * want;
        if !(self.draw_scale.is_finite() && self.draw_scale > 0.0) {
            self.draw_scale = cam;
        }
        if !self.eased.iter().all(|v| v.is_finite()) {
            self.eased = [0.0, 0.0];
        }
    }
}

impl crate::World {
    /// The camera with the fighters' `Zoom` applied.
    pub fn view(&self) -> View {
        let z = &self.view_zoom;
        let cam = self.cam_zoom;
        let plain = View {
            x: self.cam_x,
            y: self.cam_y,
            zoom: cam,
        };
        if z.time <= 0 {
            return plain;
        }
        let half = self.stage.width / 2.0;
        let mut dx = z.eased[0] / cam;
        let mut zoom = z.draw_scale.clamp(0.05, 20.0);
        let mut x = self.cam_x + dx;
        if z.stage_bound {
            let (l, r) = self.camera_limits();
            zoom = zoom.max((half * 2.0 / (r - l).max(1.0)).min(cam));
            if z.camera_bound {
                let room = (half / cam * 2.0 * (1.0 - 1.0 / z.scale)).max(0.0);
                dx = dx.clamp(-room, room);
                x = self.cam_x + dx;
            }
            let (lo, hi) = (l + half / zoom, r - half / zoom);
            x = if lo <= hi {
                x.clamp(lo, hi)
            } else {
                self.cam_x
            };
        }
        View {
            x,
            // Ikemen's camera y is in screen units
            y: (self.cam_y * cam + z.eased[1] / cam) / zoom,
            zoom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_eases_in_and_ends_at_once() {
        let mut z = Zoom::default();
        z.ease(1.0);
        let mut last = 1.0;
        for _ in 0..60 {
            z.begin();
            (z.time, z.scale, z.pos, z.lag) = (1, 1.75, [40.0, -60.0], 0.7);
            z.ease(1.0);
            assert!(z.draw_scale >= last - 1e-4, "{} < {last}", z.draw_scale);
            last = z.draw_scale;
        }
        assert!((z.draw_scale - 1.75).abs() < 0.01, "{z:?}");
        assert!((z.eased[0] - 70.0).abs() < 0.1 && (z.eased[1] + 60.0).abs() < 0.1);
        z.begin();
        z.ease(1.0);
        assert_eq!(z, Zoom::default());
        // nonsense from content never reaches the renderer
        (z.time, z.scale, z.pos) = (1, f32::NAN, [f32::INFINITY, 0.0]);
        z.ease(1.0);
        assert_eq!((z.draw_scale, z.eased), (1.0, [0.0, 0.0]));
    }
}

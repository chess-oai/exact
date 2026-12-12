//! A played spring as the presenter samples it (LLP 1055.001 §3). A box's
//! spring transition goes to Core Animation as the spring, not its samples
//! (`svg_lower::spring_spec`), and the presenter samples each distinct spring
//! once with `exact_spring_offsets`, on the grid the engine settles it on.

use exact_motion::spring::{SpringConfig, SAMPLE_RATE};

/// How many samples a spring settling in `duration` seconds takes before its
/// last, which is its target: `Running::spring_frames`' count.
pub(crate) fn samples(duration: f64) -> usize {
    (duration * SAMPLE_RATE).round() as usize
}

/// The offsets from its target of a spring released `displacement` from it
/// at `velocity`: `out[n]` at `n / SAMPLE_RATE` seconds after release.
pub fn offsets(config: &SpringConfig, displacement: f64, velocity: f64, out: &mut [f64]) {
    for (n, offset) in out.iter_mut().enumerate() {
        *offset = config
            .sample(displacement, velocity, n as f64 / SAMPLE_RATE)
            .displacement;
    }
}

/// Export the sampler from the application's static archive: a pure call the
/// presenter makes as it reads a batch, which never waits on the runtime.
#[macro_export]
macro_rules! spring_track_exports {
    () => {
        /// A spring's offsets from its target. See `exact_spring_offsets` in exact.h.
        /// # Safety
        /// `out` is null or valid for `count` aligned writes.
        #[no_mangle]
        pub unsafe extern "C" fn exact_spring_offsets(
            stiffness: f64,
            damping: f64,
            mass: f64,
            displacement: f64,
            velocity: f64,
            out: *mut f64,
            count: usize,
        ) {
            if out.is_null() || count == 0 {
                return;
            }
            // SAFETY: the caller supplies `count` writable, aligned doubles.
            let out = unsafe { ::std::slice::from_raw_parts_mut(out, count) };
            let config = $crate::spring_track::config(stiffness, damping, mass);
            $crate::spring_track::offsets(&config, displacement, velocity, out);
        }
    };
}

/// The spring with these parameters.
pub fn config(stiffness: f64, damping: f64, mass: f64) -> SpringConfig {
    SpringConfig {
        stiffness,
        damping,
        mass,
    }
}

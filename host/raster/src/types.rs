//! Fixed native-image limits and integer metadata; no source strings or bytes.

/// Unique decoded allocations plus in-flight output/scratch/copy reservations,
/// for a session made without a budget of its own, and the minimum budget.
pub const SESSION_BYTES: u64 = 32 * 1024 * 1024;
/// Minimum and maximum process-wide concurrent decodes chosen from CPU cores.
pub const MIN_RUNNING_DECODES: usize = 2;
pub const MAX_RUNNING_DECODES: usize = 4;
/// Unclaimed ready results a session may hold before admission skips it for
/// other sessions (LLP 1010 §6.3).
pub const DELIVERY_CELLS: usize = 8;

/// Bounded decode concurrency for a machine with `cores` logical CPUs:
/// `clamp(cores / 2, 2, 4)` — 2 on 2–4 core devices, 3 on 6–7 core devices,
/// 4 on 8+ core devices.
pub const fn running_decodes_for_cores(cores: usize) -> usize {
    let half = cores / 2;
    if half < MIN_RUNNING_DECODES {
        MIN_RUNNING_DECODES
    } else if half > MAX_RUNNING_DECODES {
        MAX_RUNNING_DECODES
    } else {
        half
    }
}

/// Process default decode concurrency from [`std::thread::available_parallelism`].
pub fn default_running_decodes() -> usize {
    let cores = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(MIN_RUNNING_DECODES * 2);
    running_decodes_for_cores(cores)
}
/// Queued (waiting on the budget or not), running, and ready-but-untaken
/// decodes; a delivered picture and a failed decode hold no place.
pub const PENDING_JOBS: usize = 64;
/// Live subscriptions plus detached cache entries pinned by external leases.
pub const SUBSCRIPTIONS: usize = 1024;
pub const COLD_ENTRIES: usize = 256;
pub const MAX_ENCODED_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_HEADER_BYTES: u64 = 256 * 1024;
pub const MAX_SOURCE_PIXELS: u64 = 64 * 1024 * 1024;
/// A `data:` image source's bound, in bytes of URL text, on every host (LLP
/// 1011 §2): small generated pictures, not photos (those are `app:/` files).
/// Apple's `RasterInput.dataLimit` and the web hosts' `DATA_LIMIT` are this.
pub const MAX_DATA_URL_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

/// The part of a picture a key's pixels are, when they are not all of it: a
/// picture decoded at `full` and cut to the key's `pixels` from (`x`, `y`).
/// The default (a zero `full`) is the whole picture. A different part of one
/// source at one size is a different key: nothing is served the wrong part.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub full: PixelSize,
}
impl Crop {
    /// Whether the key's pixels are the whole picture.
    pub fn whole(&self) -> bool {
        self.full.width == 0
    }
}

/// The storage a decode produces (LLP 1100 D7). Every adapter applies EXIF
/// orientation and decodes the first frame.
pub mod variant {
    /// 8-bit sRGB: a standard picture, or one an adapter can only show as sRGB.
    pub const SRGB8: u32 = 1;
    /// 8-bit in the picture's own colour space: a wide picture.
    pub const OWN8: u32 = 2;
    /// 16-bit float in the picture's own colour space: a deep picture, or an
    /// HDR picture's SDR rendition when that is deeper than 8 bits.
    pub const DEEP: u32 = 3;
    /// 16-bit float, extended range, with headroom: an HDR picture shown as HDR.
    pub const HDR: u32 = 4;
    /// 8-bit in the picture's own space for a deep or HDR picture that did not
    /// fit the budget at full depth: the budget's last resort.
    pub const REDUCED8: u32 = 5;
    /// 8-bit sRGB in a platform GPU buffer. A CPU canvas requests SRGB8
    /// to keep its own directly readable pixels within the same budget.
    pub const HARDWARE_SRGB8: u32 = 6;
    /// 8-bit sRGB from a WIC JPEG scaled from source rows when the DCT
    /// bitmap does not fit. The scaler and DCT filters produce different pixels.
    pub const WIC_STREAMED_SRGB8: u32 = 7;

    /// Bytes per pixel of a variant's output, or `None` for an unknown one.
    pub fn bytes_per_pixel(variant: u32) -> Option<u64> {
        match variant {
            SRGB8 | OWN8 | REDUCED8 | HARDWARE_SRGB8 | WIC_STREAMED_SRGB8 => Some(4),
            DEEP | HDR => Some(8),
            _ => None,
        }
    }
}

/// Source IDs belong to the adapter's bounded live/job/cache resolver mapping.
/// Never intern every visited source. `generation` identifies immutable bytes.
/// `variant` is one of [`variant`]'s storage formats.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct RasterKey {
    pub source: u64,
    pub generation: u64,
    pub pixels: PixelSize,
    pub variant: u32,
    /// Which part of the picture `pixels` are ([`Crop`]).
    pub crop: Crop,
}

/// A native view identity including its incarnation; cancellation is exact.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct ViewKey {
    pub view: u64,
    pub generation: u64,
}

/// Natural source pixels remain layout units independently of decode size/DPR.
/// The adapter enforces encoded/header limits BEFORE loading/parsing; these
/// fields let admission reject unsupported work again before decoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metadata {
    pub natural: PixelSize,
    pub encoded_bytes: u64,
    pub header_bytes: u64,
}

/// Peak concurrent storage. `copy_bytes` is a separate physical allocation,
/// not another reference to the output. The native decoder must honor these
/// bounds during allocation, not discover an excess only at completion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeCost {
    pub stride: u64,
    pub height: u32,
    pub output_bytes: u64,
    pub scratch_bytes: u64,
    pub copy_bytes: u64,
}

impl DecodeCost {
    /// Admission checks stride >= requested width * the variant's bytes per
    /// pixel ([`variant::bytes_per_pixel`]) and output bytes == stride * height.
    pub fn checked(stride: u64, height: u32, scratch: u64, copy: u64) -> Result<Self, Refusal> {
        let output_bytes = stride
            .checked_mul(u64::from(height))
            .ok_or(Refusal::Overflow)?;
        let cost = Self {
            stride,
            height,
            output_bytes,
            scratch_bytes: scratch,
            copy_bytes: copy,
        };
        cost.peak()?;
        if stride == 0 || height == 0 {
            return Err(Refusal::InvalidDimensions);
        }
        Ok(cost)
    }

    pub fn peak(self) -> Result<u64, Refusal> {
        self.output_bytes
            .checked_add(self.scratch_bytes)
            .and_then(|n| n.checked_add(self.copy_bytes))
            .ok_or(Refusal::Overflow)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Priority {
    Visible,
    Overscan,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Demand {
    pub view: ViewKey,
    pub key: RasterKey,
    pub metadata: Metadata,
    pub cost: DecodeCost,
    pub priority: Priority,
    /// Ordering within [`Priority`]; smaller values are admitted first.
    pub rank: u32,
}

/// Opaque, process-unique ID; native FFI preserves all 64 bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct RequestId(pub(crate) u64);
impl RequestId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    Overflow,
    InvalidDimensions,
    EncodedLimit,
    HeaderLimit,
    SourcePixels,
    TooLarge,
    Budget,
    QueueFull,
    SubscriberLimit,
    ConflictingMetadata,
    Paused,
    Shutdown,
    Stale,
    ActualExceedsReservation,
    DecodeFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestStatus {
    Queued,
    WaitingBudget,
    Decoding,
    Ready,
    Failed(Refusal),
}

/// Actual retained allocations at completion; scratch is no longer alive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResidentBytes {
    pub output: u64,
    pub copy: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Stats {
    pub resident_bytes: u64,
    pub reserved_bytes: u64,
    pub pinned_bytes: u64,
    /// Unpinned cache candidates, not a promise that opaque native owners drop.
    pub cold_bytes: u64,
    /// Allocations still retained after the core cache/leases have retired.
    pub retiring_bytes: u64,
    pub peak_bytes: u64,
    pub queued: usize,
    pub running: usize,
    pub ready: usize,
    pub delivery_cells: usize,
    pub pending_jobs: usize,
    pub subscribers: usize,
    /// What [`SUBSCRIPTIONS`] bounds: the requests and the pictures pinned
    /// without one.
    pub subscriptions: usize,
    pub cold_entries: usize,
    pub dedup_hits: u64,
    pub cancelled: u64,
    pub evicted: u64,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GateStats {
    pub running: usize,
    pub ready: usize,
    pub sessions: usize,
}

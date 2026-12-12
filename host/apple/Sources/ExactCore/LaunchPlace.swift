import CExact

/// Where a launch nothing named opens: the manifest's `start_url`, unless the routes' `launch=` names a place
/// (LLP 1038 D5).
extension Runtime {
    /// Pass the manifest's `start_url` before the first boot (`exact_set_launch_location`'s U+0001 mark).
    package func start(_ location: String) { launch("\u{1}" + location) }
    /// Whether the routes' `launch=` named where the running boot opened, which a host shows as a link's place.
    package var launchNamed: Bool { Owner.shared.sync { exact_route_facts(rt) & 2 != 0 } }
}

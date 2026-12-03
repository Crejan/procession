/// What main.swift starts with; real/Parts.swift or fake/Parts.swift makes it.
struct Start {
    let caller: CallerCheck
    /// Called once, after a caller passed.
    let holder: () -> Answering
}

# D-24: macOS headless strategy

- Status: Decided

## Context
macOS headless strategy. Options considered: hidden NSWindow / no window.

## Decision
**Decided:** the app bundle in `--headless` mode; transparent, mouse-transparent window behind everything, hidden from Mission Control; agent pages opt out of occlusion throttling (`_setWindowOcclusionDetectionEnabled:NO`, SPI with fallback)

## Source and evidence
Prior art confirmed the approach

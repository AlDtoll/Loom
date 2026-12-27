# Whole-page pixel comparison

Run the existing corpus preparation and projection preparation from FORMAT.md. Keep results.jsonl, bundles, telegram/profile and projection together. Each entry uses its original page.loomb, mock scripts and expected number of checkpoints. Projection supplies input events, strings, host replies and script boundaries to the Rust runtime. Its display transcript never supplies pixels.

Build the Swift recorder with the regular Release recorder options plus LOOM_PIXEL_PROOF=1. Link the existing capture-enabled loom_gpui desktop library and the bundled physics library for the current platform. The Swift recorder currently uses macOS ImageIO to read the native capture. Build the Rust adapter with the installed desktop renderer dependencies and its pinned toolchain.

    python3 -B rust/runtime-proof/native/build.py /tmp/loom-proof-native
    python3 -B rust/runtime-proof/pixels.py CORPUS/results.jsonl SWIFT_RECORDER /tmp/loom-proof-native/target/release/loom-proof-pixels PIXELS.jsonl

The output path must be new. Each row identifies the source and bundle. Each backing scale has a result. A differing frame records its step and the first differing pixel with both RGBA values or the two dimensions. An unavailable capture records the error. Equality requires both independently launched engines to exit successfully after emitting the expected number of complete frames at both scales. Nonuniform frame counts distinguish a visible drawing from a uniform window. Unrecorded inputs are identified separately in the corpus manifest.

The Swift recorder plays each script on LoomRenderer.Screen and paints it into the desktop host. Rust plays the prepared commands through the runtime-proof session, builds its own Display with the requested backing scale, and sends the display to the gpui presenter. Unbound drawing resources can prevent a Rust capture. The comparison measures the desktop capture path on the machine running both executables.

Each native frame is LPX1 followed by four little-endian u32 fields giving the zero-based checkpoint, backing scale, physical width and physical height. Exactly width × height × 4 tightly packed RGBA8 bytes follow in top-to-bottom order. The comparator checks every channel, including alpha. PNG metadata and compression do not participate.

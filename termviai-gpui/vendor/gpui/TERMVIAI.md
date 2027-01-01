# TermViAI Windows renderer patch

This directory contains the library, build script, resources, README and Apache
license from the published gpui 0.2.2 crate. The SHA256 of the upstream crate is
`979b45cfa6ec723b6f42330915a1b3769b930d02b2d505f9697f8ca602bee707`.
The manifest omits the upstream example and test targets. Cargo applies this
copy to both TermViAI and gpui-component through the desktop workspace patch.

Changes under src/platform/windows

- directx_renderer.rs and directx_renderer/recovery.rs keep the requested size
  and the atlas alive independently of the swap chain. Failed resizes discard
  the whole surface via RAII. Retries run on paint with a 250 ms backoff.
  The platform's device replacement notification bypasses the delay.
- events.rs requests a fresh scene once recovery succeeds.
- directx_atlas.rs treats stale texture IDs as fallible after a device reset.
- direct_write.rs looks up bundled fallback families before system families
  and supplies their collection to DirectWrite when registering the mapping.
- window.rs and events.rs revoke drag-and-drop during WM_DESTROY and skip
  deferred destruction once the native window has begun closing.

Run the recovery state tests from the repository root with
`cargo test --locked --manifest-path termviai-gpui/Cargo.toml --test renderer_recovery`.
When upgrading GPUI, check its resize failure and device replacement paths
before removing the local patch.

# noq-proto 1.4.0 Patches

Vendored copy of crates.io `noq-proto` 1.4.0 (excluding `.cargo-ok`, `.cargo_vcs_info.json`, and `Cargo.lock`), wired via root `Cargo.toml` `[patch.crates-io]`.

All BBRv3 congestion-control mechanics (`ProbeRTT`, `LOSS_THRESH`, and normal loss-bound adaptation) remain 100% stock. Only five minimal fixes are applied: three spec-compliant BBRv3 fixes (17 production LOC) in `src/congestion/bbr3/mod.rs` and two connection-layer fixes in `src/connection/`:

| Location | Change | Rationale |
|---|---|---|
| `Bbr3::on_end_acks` (`app_limited` re-arm, 1 LOC) | Change `else if app_limited` to `if app_limited` after clearing `self.app_limited = 0`. | When `self.delivered > self.app_limited` while the connection is still `app_limited == true`, `else if` skipped re-arming `self.app_limited`, marking the next idle-screen packet `is_app_limited = false` and letting 0.1–0.2 Mbps idle samples decay `max_bw` under zero loss. |
| `Bbr3::on_congestion_event` (`is_persistent_congestion` branch, +15 LOC) | On RFC 9002 persistent congestion only, reset `min_rtt`, `min_rtt_stamp`, `probe_rtt_min_delay`, `probe_rtt_min_stamp`, `probe_rtt_expired`, short-term/long-term bounds (`reset_short_term_model()`, `inflight_longterm`), `loss_in_round`, `max_bw`/`bw`/`max_bw_filter`, `full_bw_reached`/`reset_full_bw()`, call `enter_startup()`, and restore initial Startup `pacing_rate`. | Stock `noq-proto` only collapses `cwnd = min_pipe_cwnd` on persistent congestion while retaining stale `min_rtt` and lowered short-term/long-term bounds for up to 10s, causing multi-second crawls after 3s+ link blackouts or path shifts. |
| `Bbr3::metrics` (`bandwidth_estimate`, 1 LOC) | Report `(self.bw > 0.0).then_some((self.bw * 8.0).round() as u64)` instead of `self.max_bw * 8.0`. | `self.bw` is BBRv3's effective pacing bandwidth `min(max_bw, bw_shortterm)`. Reporting raw `max_bw` causes the video encoder to overdrive the QUIC pacer whenever loss reduces `bw_shortterm`. |
| `PendingStreamsQueue::peek`, `StreamsState::write_stream_frames`, `Connection::populate_packet` (~15 LOC) | Add `peek()` on `PendingStreamsQueue` and `min_priority: Option<i32>` filtering to `write_stream_frames`; in `populate_packet`, emit `STREAM` frames with `Some(1)` (`priority > 0`) before `DATAGRAM` and drain remaining `priority <= 0` streams with `None` after `DATAGRAM`. | Prevents full-MTU video/audio datagram bursts from starving high-priority control-plane streams (E2E-8) while keeping normal/low-priority streams behind datagrams. |
| `PathData`, `Connection::detect_spurious_loss`, `Connection::detect_lost_packets`, `Connection::handle_lost_packets` (~30 LOC) | Store per-path adaptive `packet_threshold` and `time_threshold` on `PathData` (initialized from `TransportConfig`, preserved on port rebind, reset on new path or persistent congestion); in `detect_spurious_loss` for `SpaceId::Data`, raise `packet_threshold` toward `max(ack.largest - pn) + 1` (capped at `128.max(config.packet_threshold)`) and `time_threshold` toward `max_spurious_rtt / conservative_rtt + 0.125` (capped at `2.5.max(config.time_threshold)`) on any spuriously lost packet; apply them only in `SpaceId::Data` loss detection. | RFC 9002 §6.1.1/§6.1.2 adaptive reordering thresholds: zero behavior change on non-reordering links, while preventing sustained 5G/cellular forward reordering from continuously triggering false packet/time losses and congestion events. |

## Verification on Upgrade

1. Re-copy upstream `noq-proto`, re-apply the five hunks above plus the unit tests in `src/congestion/bbr3/mod.rs` and `src/tests/mod.rs`.
2. Run:
   - `cargo check -p noq-proto -p rc-net`
   - `cargo test --manifest-path vendor/noq-proto/Cargo.toml --lib congestion::bbr3`
   - `cargo test --manifest-path vendor/noq-proto/Cargo.toml --lib stream_priority_relative_to_datagrams`
   - `cargo test --manifest-path vendor/noq-proto/Cargo.toml --lib adaptive_threshold`

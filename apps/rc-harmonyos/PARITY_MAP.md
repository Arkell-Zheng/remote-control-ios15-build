# Android -> HarmonyOS v2 Parity Map

`android_baseline_commit: 19c4dcb0f15a1f47c479695ae39dac20c449baff`

## Default 1:1 Mapping Rule

- Source: `com/rc/android/<pkg>/<Name>.kt` -> `entry/src/main/ets/v2/<pkg>/<Name>.(ts|ets)`
- Pure logic split (when a UI file contains testable logic): `entry/src/main/ets/v2/<pkg>/<Name>Logic.ts`
- Unit tests: `tests/<pkg>/<Stem>.test.ts` (run via `node tests/wave-gate.mjs`)
- Symbol parity: preserve exact Android class, enum, field, and function names; extensionless, exact-case relative imports inside `ets/v2/`.

## Explicit Exceptions

| Category | Android / Target Item | HarmonyOS v2 Disposition |
| --- | --- | --- |
| Untouched native layer | `audio/AudioPlayer.kt`, `video/VideoDecoder.kt`, `video/GlVideoSurfaceView.kt`, `nativebridge/RcNative.kt` | Keep existing C++/N-API (`entry/src/main/cpp/*`) and `libentry.so` bridge untouched; do not port into `ets/v2/`. |
| `EntryAbility.ets` lock | `MainActivity.kt` -> `entry/src/main/ets/entryability/EntryAbility.ets` | Locked outside `ets/v2/`. External share intents (`sendData` / `sendMultipleData`) deferred; UI strings bridge through `entry/src/main/ets/theme/Strings.ts`. |
| Android-only exemptions | `state/EasyTierPluginInstaller.kt`, `update/AppUpdater.kt`, `video/HevcProbe` (`HevcProbeTest.kt`) | Not ported (HarmonyOS bundles `librc_easytier.so` in the signed HAP and loads it lazily via `dlopen`; self-update and MediaCodec probe are Android-specific). |
| API gates | `KeyboardAvoidMode.NONE` (API 14+), `onAxisEvent` (API 17+), `Scroll.fadingEdge` (API 14+) | Gate or guard against target HarmonyOS SDK API level before enabling in `.ets` views. |

## Future Android Sync Workflow

1. **Diff Android baseline**: run `git diff <android_baseline_commit>..HEAD -- apps/rc-android/app/src` in the Android repo to list changed `.kt` files.
2. **Route via map & exceptions**: skip untouched native layer and Android-only exemptions; map every remaining `<pkg>/<Name>.kt` to `entry/src/main/ets/v2/<pkg>/<Name>.(ts|ets)` (and `<Name>Logic.ts` if split).
3. **Port & verify**: port logic/UI changes with 1:1 symbol names and update/add matching `tests/<pkg>/<Stem>.test.ts`; run `node tests/wave-gate.mjs --wave all` (plus Hvigor build for `.ets` / API-gated changes).
4. **Advance baseline**: update `android_baseline_commit` at the top of this file to the synced Android commit SHA.

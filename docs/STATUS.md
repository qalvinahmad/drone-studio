# Project status

An honest account of what Drone Studio does today, how each part was checked,
and what has never been tried. Updated December 2026.

**Summary: a working design tool and simulator. Not flight-ready.** Onboard
playback has flown in ArduPilot SITL (one and three drones, in calm air and in
6 m/s gusty wind with GPS error); nothing has run on
hardware, and PX4 and streaming mode have not run against real firmware.

## How to read this

| Label | Meaning |
| --- | --- |
| Verified | Checked by automated tests against an independent reference |
| Self-consistent | Tested, but only against code or fakes written in this project |
| Untested | Written, never exercised |
| Missing | Not built |

## Show design

| Part | Status | Evidence |
| --- | --- | --- |
| Scenes, transitions, takeoff and landing | Verified | Unit tests; demo project bakes and validates clean |
| Assignment (no crossings) | Self-consistent | Hungarian plus untangle up to 400 drones, bisection above; tests check for crossings |
| Safety validator | Verified | On a Skybrush-made show, its closest approach matches a brute-force 100 Hz search to 0.1 mm (`tests/skyc_third_party.rs`) |
| 56,000 drones | Self-consistent | `examples/scale.rs`: bake 24–40 s, validate 34–37 s, safe, closest pair 1.54 m, on an Apple Silicon laptop |
| Music beat detection | Untested | Runs in the browser (`ui/src/music.ts`); no automated test |

The validator checks straight chords between 10 Hz samples and widens the
separation limit by a margin computed from the peak acceleration, so a pass
means the real curve also passes. It reports every breach as an error;
nothing is a warning.

## File formats

| Part | Status | Evidence |
| --- | --- | --- |
| `.skyc` import | Verified | Skybrush Live's `demo.skyc` (20 drones): all positions match an independent Bézier evaluation of the file, error 0.0000 m over 73,780 samples |
| `.skyc` export | Self-consistent | Round-trips through our importer. Not yet opened in Skybrush Live or Skybrush Studio |
| CSV export | Self-consistent | Format follows common show tools; no third-party reader tested |

Found by the third-party test and fixed: light programs that run past the last
trajectory point no longer lengthen the show, and a `.skyc` file is no longer
held to a minimum altitude (the format has none). Limits a file leaves unset are
named in the import notes.

The Skybrush demo show itself breaks its own 5 m `minDistance` (two drones pass
3.78 m apart at 12.4 s). Drone Studio reports this; it is the file, not a bug.

## Operator and flight

| Part | Status | Evidence |
| --- | --- | --- |
| Readiness stages, commands, failsafes | Self-consistent | `src/live/tests.rs` against the built-in simulator |
| Simulator | Self-consistent | Point-mass bodies with a position controller and battery model. Not a flight dynamics model |
| Operator at 56,000 drones | Self-consistent | 7.2 ms per 10 Hz tick (simulated) |
| MAVLink: ArduPilot GUIDED, PX4 OFFBOARD | Self-consistent | A fake autopilot imitating rules read from ArduPilot and PX4 sources (arm only in external-control mode, PX4 refuses OFFBOARD without a setpoint stream). Never run against real firmware |
| MAVFTP upload with CRC check | Verified in SITL | `examples/sitl.rs` against ArduCopter 4.8.0-dev SITL: three drones uploaded and CRC-checked in 0.4 s over local UDP |
| Onboard Lua player | Verified in SITL | Loads the file, checks its pad, arms in GUIDED, takes off, follows the track and lands, inside real ArduCopter SITL. Also run against a mock in `tests/lua_player.rs` |
| GPS-time start handover (`SHOW_*` parameters) | Verified in SITL | The station's clock follows the drones' GPS clock (`SYSTEM_TIME`), not the computer's |
| Track following, onboard, calm air | Measured in SITL | Simple quad model, `PSC_*_JERK` 20. 3 drones, 38 s show: RMS 0.22 m, worst 0.9 m; the drones run about 0.1 s late. Most of the rest is ArduCopter's own position tracking during moves (0.2 to 0.3 m behind its shaped target) |
| Track following, onboard, wind and GPS error | Measured in SITL | 6 m/s wind with gusts (`SIM_WIND_TURB` 2) and 0.5 m of GPS wander. Where each autopilot thinks it is: RMS 0.27 m, worst 0.67 m. Where it really is: RMS 0.59 m, worst 1.2 m. The difference is GPS error the autopilot cannot see; RTK GPS is the fix, not tuning. Measured from the logs with `scripts/sitl_truth.py` |
| Position controller tuning | Measured in SITL, not adopted | Raising `PSC_NE_POS_P` 1 to 1.5, `PSC_NE_VEL_P` 2 to 3 and `PSC_D_POS_P` 1 to 1.5 cut the estimated error from RMS 0.27 to 0.19 m (true error 0.59 to 0.53 m), but ArduCopter's land detector then missed 4 of 6 landings in wind and kept the motors running on the ground. With default gains it caught 6 of 6. Gains belong to each airframe's own tuning, not to the show |
| Landing guard | Verified in SITL | After the show's LAND, the player disarms a drone that is below 0.5 m, not moving vertically and still armed for 5 s; it disarmed the two drones the land detector missed. The station also raises a critical alert when a MAVLink drone stays armed on the ground for 10 s (streaming mode has no onboard guard) |
| Streaming mode, PX4 | Self-consistent | Fake autopilot only |
| Hardware | Missing | |

Found by SITL and fixed (each now covered by a test against the fake autopilot):

- The station declared a drone ready before its EKF had a position. ArduPilot's
  pre-arm bit is judged for the current mode, and GUIDED arming then failed.
  The station now reads `EKF_STATUS_REPORT`.
- A drone that had not yet locked GNSS reported a guessed position and was
  paired with the wrong pad. Positions now count only with a 3D fix.
- ArduCopter's default GUIDED limits (`WP_SPD_UP` 2.5, `WP_SPD_DN` 1.5 m/s,
  `WP_ACC_Z` 1 m/s²) are below what a show needs. Drones lagged and then
  overshot by up to 9 m. The station now reads these parameters (and the older
  `WPNAV_*` names) and blocks preflight when they are below the show's limits.
- The station's countdown drifted from the drones' GPS time, and a planned
  landing at the end raised a false "left control" alarm.
- ArduCopter's default jerk limit (`PSC_NE_JERK`, `PSC_D_JERK`, 5 m/s³) is
  below what the uploaded keys ask (about 10 m/s³ for the test show). The
  controller lagged in the climb, overshot, and even descended while the track
  climbed: 3.6 m worst. Validation now reports the design's jerk, the upload
  measures the jerk of each fitted track, and preflight blocks a drone whose
  jerk limits are lower (also under the old `PSC_JERK_*` names).
- The player read GPS time only as fresh as the last fix (5 Hz), so it ran
  about 0.1 s late. It now carries the time forward from the fix, as ArduPilot
  does for `SYSTEM_TIME`.
- The player sends acceleration with each setpoint, issues its takeoff 1.0 s
  before show time (the measured spool-up), and follows the track from 0.3 m up.
- Worst deviation for one drone as each fix went in: 9.5 m (defaults), 3.6 m
  (speed and acceleration limits raised), 1.5 m (jerk 20), 1.1 m (GPS time
  carried forward), 0.9 m (takeoff timing).
- The SITL harness compared each connected drone's position with the slot of
  the same number; drones connect in any order, so it now uses each drone's
  assigned slot.
- In wind with raised position gains, ArduCopter's land detector missed
  landings: throttle at zero but the attitude controller still drove the motors
  (PWM up to 1790) on the ground. The player now disarms such a drone, and the
  station warns the operator not to approach it.

How SITL was built: ArduPilot master, `./waf configure --board sitl && ./waf copter`.
On macOS with Xcode 26, the linker rejects the `PACKED` `AP_FWVersion` struct;
we removed `PACKED` locally for that build only. Run the test with
`AP_ROOT=<checkout> cargo run --release --no-default-features --example sitl -- 3`.
Add wind and GPS error with `DS_SIM="SIM_WIND_SPD 6;SIM_WIND_TURB 2;SIM_GPS1_HNSE 0.5;SIM_GPS1_NOISE 0.5"`,
then compare true and estimated positions with
`AP_ROOT=<checkout> python3 scripts/sitl_truth.py <run folder>`.

Known limits when flying:

- **One MAVLink link carries at most about 250 system IDs.** Larger fleets need
  several links or a different addressing scheme. This is not handled yet.
- **Streaming mode needs n × 10 messages per second.** It suits small fleets
  on a good network only. Large fleets must use onboard playback.
- **Onboard playback needs ArduPilot with Lua scripting.** PX4 is streaming only.
- **Uploading over the radio is slow.** Each drone's track is sent over MAVFTP;
  on a telemetry radio this can take minutes per drone. Upload on the ground over
  Wi-Fi or a wired link.
- **PX4 ignores MAVLink LED commands.** Lights on PX4 need a separate controller.
- **The geofence lives in the app only.** It is not uploaded to the autopilots.
- **Upload status is honest per mode.** In streaming mode no drone is marked as
  having received the show, because nothing is stored on board.

## AI

| Part | Status | Evidence |
| --- | --- | --- |
| Tool registry (design tools only, no flight tools) | Verified | Unit tests; MCP `tools/list` checked end-to-end |
| MCP server (Streamable HTTP and stdio bridge) | Self-consistent | JSON-RPC checked with curl and Playwright; origin guard rejects other sites |
| In-app agent loop | Self-consistent | `tests/ai_agent.rs` against a mock Messages API: tools run, results return in one message, thinking blocks are passed back unchanged, history only grows |
| Behaviour with a real Claude model | Untested | No API key was used during development. How well the model designs shows is unknown |

## Interface

| Part | Status | Evidence |
| --- | --- | --- |
| Studio, Operator, Viewer | Verified in a browser | Playwright with Chrome (`ui/e2e`): load, edit, save, undo, AI pill with an attachment, MCP edits appearing live, operator handoff |
| Desktop window (macOS) | Manually checked | Built and opened as an app bundle; Windows and Linux not tried |
| README screenshots and demo GIF | Generated | `scripts/capture-docs.sh` drives the release build with Playwright against a local AI mock |
| Web demo (read-only Viewer) | Manually checked | Built by `scripts/build-demo.sh` from the real server's output; opened in a browser at <https://qalvinahmad.github.io/drone-studio/> |
| Viewer at 56,000 drones | Self-consistent | WebAssembly evaluator plus a 17-byte-per-drone binary frame; frame rate depends on the GPU |

## Before a first flight

1. Fly many more drones in SITL. Three have flown, in calm air and in gusty
   wind; a large fleet has not.
2. Fit RTK GPS. With 0.5 m of GPS error the drones were really off by about
   twice what they believed.
3. Measure the takeoff spool-up time on the real airframe and adjust
   `TAKEOFF_LEAD_S` in the player (1.0 s in SITL).
4. Open an exported `.skyc` in Skybrush Studio or Live.
5. One drone without propellers, on the bench, through every operator command.
6. One drone flying, with a safety pilot and an independent kill switch.

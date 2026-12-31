<div align="center">

<img src="docs/images/icon.png" width="96" height="96" alt="Drone Studio icon: a constellation of lit drones">

# Drone Studio

**Design, check, fly and watch drone light shows from one desktop application.**

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/rust-2024%20edition-b7410e?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![React 19](https://img.shields.io/badge/react-19-149eca?logo=react&logoColor=white)](https://react.dev)
[![TypeScript](https://img.shields.io/badge/typescript-strict-3178c6?logo=typescript&logoColor=white)](ui/tsconfig.json)
[![MAVLink](https://img.shields.io/badge/MAVLink-ArduPilot%20%7C%20PX4-2b6cb0)](https://mavlink.io)
[![ArduPilot SITL](https://img.shields.io/badge/ArduPilot%20SITL-3%20drones%2C%20wind%20tested-success)](docs/STATUS.md)
[![MCP server](https://img.shields.io/badge/MCP-server-6b4fbb)](https://modelcontextprotocol.io)
[![Status: not flight-ready](https://img.shields.io/badge/status-not%20flight--ready-orange)](docs/STATUS.md)
[![Live demo](https://img.shields.io/badge/demo-live%20on%20GitHub%20Pages-0b1130?logo=github&logoColor=white)](https://qalvinahmad.github.io/drone-studio/)

[Live demo](https://qalvinahmad.github.io/drone-studio/) ·
[Project status](docs/STATUS.md) ·
[Quick start](#quick-start) ·
[Flying real drones](#flying-real-drones) ·
[Contributing](#contributing)

<img src="docs/images/demo.gif" width="860" alt="A 150-drone show playing at double speed in the Studio: the fleet flies from a star into the word HALO while the upcoming-lights strip and the timeline advance">

</div>

Drone Studio puts the choreography studio, the operator console and the audience
viewer in one program. The engine is Rust; the interface is React and TypeScript,
compiled into the same binary. It is built for large fleets: the target is
56,000 coordinated drones in one show.

The [live demo](https://qalvinahmad.github.io/drone-studio/) plays the bundled show in
your browser (read-only; designing, the AI assistant and the operator console
are in the desktop app).

> [!WARNING]
> **Not flight-ready.** Onboard playback has flown in ArduPilot SITL with up
> to three drones, in calm air and in 6 m/s gusty wind; nothing has flown on
> hardware. Read [docs/STATUS.md](docs/STATUS.md) before connecting a drone.

> [!NOTE]
> The interface text is in Indonesian for now. The code, the docs and this
> README are in English.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/images/studio.png" alt="Studio: scene list, 3D preview of a text formation, upcoming lights, scene settings and the timeline"></td>
    <td width="50%"><img src="docs/images/operator.png" alt="Operator console flying the simulated fleet, with readiness stages, live positions and alerts"></td>
  </tr>
  <tr>
    <td><b>Studio.</b> Scenes, the safety chip, a 3D preview with frame rate and drone count, and the lights coming up in the next 8 seconds.</td>
    <td><b>Operator.</b> The built-in simulated fleet in flight: readiness stages, live positions, battery and alerts.</td>
  </tr>
  <tr>
    <td><img src="docs/images/ai.png" alt="The AI pill expanded into a basket with an attached image, showing the tools it ran and that the show stayed safe"></td>
    <td><img src="docs/images/viewer.png" alt="Audience viewer showing 150 drones in a heart formation over the venue"></td>
  </tr>
  <tr>
    <td><b>AI assistant.</b> The pill at the bottom grows into a basket for images and video, then reports each tool it ran and whether the show is still safe.</td>
    <td><b>Viewer.</b> The audience view, also served to other devices on your network.</td>
  </tr>
</table>

## Features

- **Studio.** Build a show from scenes (sphere, ring, disc, grid, cube, vortex,
  heart, star, wave, text, or any image). Takeoff, transitions, return and
  landing are generated. Drone-to-slot assignment avoids crossings, and
  scenes can snap to the beat of your music.
- **Safety check on every edit.** Minimum separation, altitude, horizontal and
  vertical speed, acceleration, geofence and flight time are checked between
  samples, not only at them. A show that breaks a limit cannot be launched.
- **Operator.** Seven readiness stages, from show to authorization. Commands
  for hold, safe return on a fresh collision-free path, land in place and motor
  kill. A built-in simulated fleet, with failure drills (jamming, spoofing,
  lost link, low battery, motor failure).
- **Viewer.** A 3D audience view; other devices on your network can watch.
- **HUD.** Frame rate, fleet battery, and a strip of the lights about to come on
  in the next 8 seconds.
- **MAVLink.** ArduPilot (GUIDED) and PX4 (OFFBOARD) over UDP. Either stream
  setpoints from the station, or upload each drone's track over MAVFTP and let
  an onboard Lua player fly it from GPS time (ArduPilot only).
- **Skybrush `.skyc`.** Export and import. Import is tested against a show made
  by Skybrush itself, not only against our own exporter.
- **AI.** An assistant inside the app (a pill at the bottom of the screen that
  also takes images and video) and an [MCP](https://modelcontextprotocol.io)
  server, so Claude Code, Claude Desktop or any MCP client can design shows.
  Both edit designs only; neither can fly a drone.

## Quick start

Requirements: Rust (stable, edition 2024), Node.js 20+, and on macOS the Xcode
Command Line Tools.

```bash
git clone <this repository> drone-studio
cd drone-studio
(cd ui && npm ci && npm run build)
cargo run --release
```

On macOS, `packaging/macos.sh` builds `dist/Drone Studio.app`.

Without a window (for a server, or to use your own browser):

```bash
cargo run --release --no-default-features -- --headless
```

| Option | Meaning |
| --- | --- |
| `--headless` | no window; open the printed address in a browser |
| `--lan` | devices on your network can watch, but not command |
| `--port <n>` | server port (default 7788, or a free one if taken) |
| `--data <dir>` | where projects and music are kept (default: the OS data folder, `Drone Studio`) |
| `mcp [--port <n>]` | stdio MCP bridge to a running app (see below) |

## AI assistant

The assistant edits the open project through the same tools the MCP server
exposes: list, open and create projects, change settings, add, edit, move and
remove scenes, turn an image into a scene, and read live status. After every
edit it reports whether the show is still safe.

It calls the Claude API directly with your key:

```bash
export ANTHROPIC_API_KEY=sk-ant-...
cargo run --release
```

Only `ANTHROPIC_API_KEY` is read. Credentials from other tools (for example a
Claude Code session's `ANTHROPIC_AUTH_TOKEN`) are deliberately ignored, so the
app never spends someone else's account. Usage is billed to the key's
organization. `DRONE_STUDIO_API_URL` points the app at another endpoint, such
as your own gateway or a test mock.

Details:

- Model `claude-opus-5-5` with adaptive thinking, through the Messages API with a
  local tool loop (the tools act on local files, so the loop runs locally too).
- Server-side refusal fallbacks are on (`fallbacks: "default"`).
- Images are resized in the browser to at most 1568 px; a video becomes six
  evenly spaced frames. Up to 20 images per message.
- Every AI change is one undo step in the Studio.

## MCP server

While Drone Studio runs, it serves MCP (Streamable HTTP) at
`http://127.0.0.1:7788/mcp`. Only local clients are accepted; requests from
other origins are refused.

Claude Code:

```bash
claude mcp add --transport http drone-studio http://127.0.0.1:7788/mcp
```

Clients that only speak stdio can use the bridge, which forwards to the
running app:

```json
{
  "mcpServers": {
    "drone-studio": { "command": "/path/to/drone-studio", "args": ["mcp", "--port", "7788"] }
  }
}
```

Edits made over MCP show up in the open Studio within a few seconds and can be
undone there.

## Flying real drones

Read [docs/STATUS.md](docs/STATUS.md) first. In short:

1. Start in SITL, then one drone without propellers, then one drone flying,
   then a few.
2. Send each drone's MAVLink UDP output to port 14550 of this computer. Every
   drone needs its own system ID, `MAV_SYSID` (`SYSID_THISMAV` before 4.7;
   MAVLink allows at most about 250 per link).
3. ArduPilot: set `NTF_LED_OVERRIDE=1` for lights and set `FS_GCS_ENABLE`
   (the default 0 keeps a drone hovering when the link drops). For onboard
   playback, install `onboard/show_player.lua` in `APM/scripts`.
   Raise the GUIDED limits above the show's: ArduCopter's defaults are too slow
   for most shows, and preflight names each parameter that is too low
   (`WP_SPD_UP`, `WP_SPD_DN`, `WP_ACC`, `WP_ACC_Z`, and the jerk limits
   `PSC_NE_JERK`, `PSC_D_JERK`; before 4.7 `WPNAV_*` in cm/s and
   `PSC_JERK_XY`, `PSC_JERK_Z`). The default jerk, 5 m/s³, made SITL drones
   stray 3.6 m; 20 m/s³ brought that down to 0.9 m.
4. Use RTK GPS. In SITL with 0.5 m of simulated GPS error, each drone's real
   position was off by twice what its own estimate showed; no controller
   tuning can remove an error the autopilot cannot see. Keep each airframe's
   own position-controller gains: raising them in SITL trimmed 0.07 m but made
   ArduCopter miss landings and keep its motors running on the ground. The
   player disarms such a drone after 5 s, and the station warns the operator.
5. PX4: streaming only. PX4 ignores MAVLink LED commands, so lights need a
   separate controller. Configure the OFFBOARD-loss action.
6. The app's geofence is not sent to the drones. Set one in each autopilot.

Permits, NOTAMs, a safety pilot and everything a regulator asks for remain the
organizer's responsibility.

## Development

Screenshots and the demo GIF in `docs/images` are generated, not hand-made:
`scripts/capture-docs.sh` drives the release build with Playwright (the AI
talks to a local mock, so no key is used) and turns the recording into a GIF.

```bash
cargo test --release --no-default-features --workspace   # Rust: engine, MAVLink fakes, Lua player, AI agent, .skyc
(cd ui && npm run typecheck)
(cd ui && npx playwright test)                            # end-to-end, needs a release build and Chrome
scripts/build-wasm.sh                                     # rebuild the viewer's WebAssembly evaluator
scripts/build-demo.sh                                     # read-only web demo in ui/dist-demo
scripts/capture-docs.sh                                   # README screenshots and demo GIF
AP_ROOT=~/ardupilot cargo run --release --no-default-features --example sitl -- 3   # fly 3 drones in ArduPilot SITL
AP_ROOT=~/ardupilot python3 scripts/sitl_truth.py /tmp/ds-sitl-<pid>               # true vs estimated position from the SITL logs
```

| Path | Contents |
| --- | --- |
| `core/` | `show-core`: the show model and evaluator shared by the server and the browser |
| `wasm/` | `show-core` compiled to WebAssembly for the viewer |
| `src/choreo/` | shapes, assignment, transitions, lights, validation |
| `src/live/` | operator engine, simulator, MAVLink, MAVFTP |
| `src/ai/` | tool registry, MCP server, in-app agent |
| `src/export.rs` | `.skyc` and CSV export, `.skyc` import |
| `onboard/` | ArduPilot Lua show player |
| `scripts/` | build, demo, screenshot and SITL analysis scripts |
| `docs/` | project status and the README images |
| `ui/` | React interface and Playwright tests |
| `examples/` | profiling and scale tools (`cargo run --release --example scale`) |

Coordinates: x to the audience's right, y away from the audience, z up, in
metres, with the origin at the centre of the launch pad.

## Tech stack

Rust · React · TypeScript · Vite · mavlink · ardupilot · px4 · MCP · Vercel

## How it works

1. **Design.** You place scenes on a timeline. The engine works out the points of each formation and which drone goes to which point, so that paths do not cross.
2. **Bake.** The show is stored as formations and the pieces of motion between them, not as a position for every frame. Memory grows with drones and scenes, which is what makes large fleets possible.
3. **Check.** Distance, height, speed, acceleration, geofence and flight time are checked, including the movement between two samples. A show that breaks a limit cannot be launched.
4. **Play.** The studio, the simulation, the export and the browser viewer all ask the same Rust code where a drone is at a given time. The viewer runs that code as WebAssembly.
5. **Fly.** Each drone gets its own file and plays it with a Lua script, timed by GPS. The ground station only authorises and starts the show.

Step 5 has been flown in the ArduPilot simulator only, never on hardware. See [the project status](docs/STATUS.md).

## Documentation

- [Changelog](CHANGELOG.md): what changed and when

## Contributing

Issues and pull requests are welcome. Please run the Rust tests and the UI
type check before sending a change, and add a test for any behaviour that a
drone depends on.

## License

[Apache-2.0](LICENSE).

The code here was written from scratch. Skybrush (GPL-3.0) and
mavsdk_drone_show (PolyForm Noncommercial) were read as references for file
formats and workflows; no code was copied from them. The third-party `.skyc`
test reads Skybrush Live's demo show from a local archive at test time and
does not ship it.

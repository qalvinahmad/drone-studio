//! Contract test for `onboard/show_player.lua`.
//!
//! Compiles ArduPilot's bundled Lua 5.3 with `LUA_32BITS=1` (as vehicle
//! builds use it), runs the player against a scripted mock of the bindings
//! (`tests/lua/mock_ardupilot.lua`) and compares the positions and colours it
//! commands with the engine's own evaluation of the same show.
//!
//! What this proves: the file format, 32-bit float arithmetic, key seeking,
//! timing from GPS time and the arm/takeoff/follow/land sequence agree with
//! the engine. What it does not prove: anything about real ArduPilot
//! behaviour (SITL or hardware), which the mock does not model.
//!
//! Skipped when the ArduPilot sources or a C compiler are missing. Point
//! `DS_ARDUPILOT_LUA` at `libraries/AP_Scripting/lua/src` to use another copy.

use drone_studio::{choreo::bake::bake, demo, export::track_of};
use show_core::track::{Anchor, encode_onboard};
use std::{path::PathBuf, process::Command};

fn lua32() -> Option<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = std::env::var_os("DS_ARDUPILOT_LUA")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("../brand/ardupilot-master/libraries/AP_Scripting/lua/src"));
    if !src.join("lua.c").exists() {
        eprintln!("skipped: no ArduPilot Lua sources at {}", src.display());
        return None;
    }
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lua32");
    if out.exists() {
        return Some(out);
    }
    let files: Vec<PathBuf> = std::fs::read_dir(&src)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "c") && p.file_name().is_some_and(|n| n != "luac.c" && n != "lua.c"))
        .collect();
    if Command::new("cc").arg("--version").output().is_err() {
        eprintln!("skipped: no C compiler (cc)");
        return None;
    }
    // ArduPilot's copy includes two HAL headers; on a host the C library
    // provides what they stand for.
    let shim = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lua32-shim");
    std::fs::create_dir_all(shim.join("AP_Filesystem")).unwrap();
    std::fs::create_dir_all(shim.join("AP_HAL")).unwrap();
    std::fs::create_dir_all(shim.join("AP_Scripting")).unwrap();
    std::fs::write(
        shim.join("AP_Scripting/lua_common_defs.h"),
        "#pragma once\n#define SCRIPTING_DIRECTORY \"./scripts\"\nint lua_get_current_env_ref();\nconst char* lua_get_modules_path();\nvoid lua_abort(void) __attribute__((noreturn));\n",
    )
    .unwrap();
    // On the vehicle each script has its own environment table; a host
    // interpreter runs one script, so the globals table stands in for it.
    // ArduPilot's lua.c has no `main`, so the host needs a small one.
    std::fs::write(
        shim.join("hooks.c"),
        "#include <stdlib.h>\n#include <stdint.h>\n#include \"lua.h\"\nint lua_get_current_env_ref(){return LUA_RIDX_GLOBALS;}\nconst char* lua_get_modules_path(){return \"./?.lua\";}\nvoid lua_abort(void){abort();}\n\
#include <stdio.h>\n#include \"lauxlib.h\"\n#include \"lualib.h\"\n\
static void*al(void*u,void*p,size_t o,size_t n){(void)u;(void)o;if(!n){free(p);return NULL;}return realloc(p,n);}\
int main(int argc,char**argv){lua_State*L=lua_newstate(al,NULL);luaL_openlibs(L);\
lua_createtable(L,argc,0);for(int i=1;i<argc;i++){lua_pushstring(L,argv[i]);lua_rawseti(L,-2,i-1);}lua_setglobal(L,\"arg\");\
if(luaL_dofile(L,argv[1])){fprintf(stderr,\"%s\\n\",lua_tostring(L,-1));return 1;}return 0;}\n",
    )
    .unwrap();
    std::fs::write(shim.join("AP_Filesystem/posix_compat.h"), "#include <stdio.h>\n").unwrap();
    std::fs::write(
        shim.join("AP_HAL/ap_setjmp.h"),
        "#include <setjmp.h>\n#define ap_jmp_buf jmp_buf\n#define ap_setjmp setjmp\n#define ap_longjmp longjmp\n",
    )
    .unwrap();
    let res = Command::new("cc")
        .args(["-O2", "-std=gnu99", "-DLUA_32BITS=1", "-DARDUPILOT_BUILD", "-DLUA_USE_POSIX", "-w", "-I"])
        .arg(&shim)
        .arg("-I")
        .arg(&src)
        .arg(shim.join("hooks.c"))
        .arg("-o")
        .arg(&out)
        .args(&files)
        .arg("-lm")
        .output()
        .unwrap();
    assert!(res.status.success(), "ArduPilot's Lua did not compile:\n{}", String::from_utf8_lossy(&res.stderr));
    Some(out)
}

#[test]
fn lua_player_follows_the_engine_under_lua_32bits() {
    let Some(lua) = lua32() else { return };
    let mut p = demo::project();
    p.venue.lat = -7.7956;
    p.venue.lon = 110.3695;
    p.venue.heading = 30.0;
    let show = bake(&p);
    let slot = show.n / 2;
    let (track, err) = track_of(&show, slot, 0.02);
    assert!(err <= 0.02);
    let anchor = Anchor {
        lat_e7: (p.venue.lat * 1e7).round() as i32,
        lon_e7: (p.venue.lon * 1e7).round() as i32,
        heading: p.venue.heading as f32,
    };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("lua_player");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("in.dstr");
    std::fs::write(&file, encode_onboard(slot as u32, &anchor, &track)).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new(&lua)
        .current_dir(&dir)
        .arg(root.join("tests/lua/mock_ardupilot.lua"))
        .arg(root.join("onboard/show_player.lua"))
        .arg(&file)
        .args(["0", &format!("{}", show.duration() + 3.0)])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "lua failed: {}\n{}", String::from_utf8_lossy(&out.stderr), text);
    let states: Vec<&str> = text.lines().filter(|l| l.starts_with("state")).collect();
    // Off its pad the player must refuse (-4); the file itself was accepted.
    assert_eq!(states[0], "state -4", "refuses to start away from its pad");
    assert_eq!(states[1], "state 2", "ready once on its pad");
    assert_eq!(*states.last().unwrap(), "state 5 mode 9", "lands at the end");
    assert!(text.contains("hover armed true"), "disarmed a drone hovering in LAND:\n{text}");
    assert!(text.contains("ground armed false"), "disarms a landed drone the land detector missed:\n{text}");

    let mut checked = 0;
    let (mut worst, mut worst_col) = (0.0f64, 0u8);
    for l in text.lines().filter(|l| l.starts_with("pos")) {
        let v: Vec<f64> = l.split_whitespace().skip(1).map(|x| x.parse().unwrap()).collect();
        let t = v[0];
        if t <= 1.0 || t >= show.duration() {
            continue;
        }
        // The log is written after the 50 ms step that followed the command.
        let err = |t: f64| {
            let want = show.sample(t, slot);
            (0..3).map(|k| (want[k] - v[1 + k]).powi(2)).sum::<f64>().sqrt()
        };
        let d = err(t - 0.05).min(err(t));
        worst = worst.max(d);
        // Colours are compared against the fitted track a frame earlier too:
        // the LED is set before the position on each 50 ms step.
        let c = show.color(t, slot);
        let c2 = show.color(t - 0.05, slot);
        let dc = (0..3).map(|k| (c[k].abs_diff(v[4 + k] as u8)).min(c2[k].abs_diff(v[4 + k] as u8))).max().unwrap();
        worst_col = worst_col.max(dc);
        checked += 1;
    }
    eprintln!("{checked} samples, worst position {worst:.4} m, worst colour {worst_col}");
    assert!(checked as f64 > show.duration(), "only {checked} samples");
    // Fit tolerance 2 cm plus float32 rounding.
    assert!(worst <= 0.03, "worst position error {worst:.3} m");
    assert!(worst_col <= 4, "worst colour error {worst_col}");
}

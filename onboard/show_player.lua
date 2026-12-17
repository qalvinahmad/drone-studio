-- Drone Studio onboard show player for ArduCopter (Lua scripting).
--
-- Plays one drone's part of a show from a "DSTR" file written by Drone
-- Studio and uploaded over MAVFTP. The ground station only authorizes and
-- starts the show; timing comes from GPS time, so the fleet stays in sync
-- without a radio stream. Written for ArduPilot's Lua build, which uses
-- 32-bit floats and 32-bit integers (LUA_32BITS).
--
-- Status: checked against a scripted mock of the ArduPilot bindings in
-- Drone Studio's test suite, and flown in ArduCopter SITL (examples/sitl.rs).
-- It has NOT flown on real hardware.
--
-- Parameters (table SHOW_):
--   SHOW_AUTH     1 = show authorized by the operator
--   SHOW_CMD      0 idle, 1 run at the start time, 2 abort (LAND now)
--   SHOW_WEEK     GPS week of the start time
--   SHOW_TOW_S    start time, whole seconds of the GPS week
--   SHOW_TOW_MS   start time, milliseconds part (0..999)
--   SHOW_PAD_M    allowed distance from the assigned pad before takeoff
--   SHOW_TKOFF_M  height of the initial takeoff; the track is followed from 0.3 m up
--   SHOW_STATE    written by this script, see STATE below
--   SHOW_INDEX    written by this script: the slot index in the file

local PARAM_KEY = 77
local FILES = { "/APM/show.dstr", "APM/show.dstr", "show.dstr" }
local MODE_GUIDED, MODE_LAND = 4, 9
local PERIOD_MS = 50
-- ArduCopter leaves the ground about 1.05 s after the takeoff command (motor
-- spool-up, measured in SITL with PSC_*_JERK 20); the command goes out this
-- early so the drone lifts at show time 0. Real airframes differ: check the
-- takeoff in the flight log and adjust.
local TAKEOFF_LEAD_S = 1.0
-- Height above home from which the track is followed. Below it the takeoff
-- command flies, since GUIDED ignores setpoints while it still counts as landed.
local FOLLOW_FROM_CM = 30
-- After the show's LAND: a drone this low, not climbing or sinking, and still
-- armed this long is on the ground and ArduCopter's land detector missed it.
-- Seen in SITL with wind, GPS drift and a raised PSC_NE_VEL_I: the attitude
-- controller kept driving the motors on the ground (PWM up to 1790).
local GROUND_CM, GROUND_STILL_MS = 50, 5000
local HEADER, KEY, COLOR = 40, 28, 8

local STATE = {
  NO_FILE = -1, BAD_FILE = -2, BAD_CRC = -3, WRONG_PAD = -4, NO_POSITION = -5,
  BOOT = 0, FILE_OK = 1, READY = 2, ARMING = 3, FLYING = 4, DONE = 5, TAKEN_OVER = 6, ABORTED = 7,
}

assert(param:add_table(PARAM_KEY, "SHOW_", 9), "SHOW_ param table")
local names = { "AUTH", "CMD", "WEEK", "TOW_S", "TOW_MS", "PAD_M", "TKOFF_M", "STATE", "INDEX" }
local defaults = { 0, 0, 0, 0, 0, 2, 1.5, 0, -1 }
for i = 1, #names do
  param:add_param(PARAM_KEY, i, names[i], defaults[i])
end

local f, path
local K, C, duration, index
local anchor, heading_sin, heading_cos
local state = STATE.BOOT
local key_at, key_a, key_b = -1, nil, nil
local col_at, col_a, col_b = -1, nil, nil
local next_try_ms = 0
local still_since

local function set_state(s)
  if s ~= state then
    state = s
    param:set("SHOW_STATE", s)
  end
end

local function read_at(offset, len)
  f:seek("set", offset)
  return f:read(len)
end

local function open_file()
  for i = 1, #FILES do
    f = io.open(FILES[i], "rb")
    if f then
      path = FILES[i]
      break
    end
  end
  if not f then
    return STATE.NO_FILE
  end
  local h = f:read(HEADER)
  if not h or #h < HEADER or string.sub(h, 1, 4) ~= "DSTR" then
    return STATE.BAD_FILE
  end
  local version, _, idx, k, c, dur, lat, lon, hdg = string.unpack("<I2I2i4i4i4fi4i4f", h, 5)
  if version ~= 1 or k < 2 or c < 0 then
    return STATE.BAD_FILE
  end
  local size = f:seek("end")
  if size ~= HEADER + k * KEY + c * COLOR + 4 then
    return STATE.BAD_FILE
  end
  local stored = string.unpack("<i4", read_at(size - 4, 4))
  -- fs:crc32 covers the whole file; the stored CRC covers all but its own 4 bytes,
  -- so the ground station verifies the CRC with MAVFTP CalcFileCRC32 instead.
  -- Here only the stored value is kept for the log.
  index, K, C, duration = idx, k, c, dur
  anchor = Location()
  anchor:lat(lat)
  anchor:lng(lon)
  local r = math.rad(hdg)
  heading_sin, heading_cos = math.sin(r), math.cos(r)
  param:set("SHOW_INDEX", idx)
  gcs:send_text(6, string.format("Show: %s slot %d, %d keys, %.0f s, crc %08x", path, idx, k, dur, stored))
  return STATE.FILE_OK
end

local function key(i)
  local t, x, y, z, vx, vy, vz = string.unpack("<fffffff", read_at(HEADER + i * KEY, KEY))
  return { t, x, y, z, vx, vy, vz }
end

local function color(i)
  local t, r, g, b = string.unpack("<fBBB", read_at(HEADER + K * KEY + i * COLOR, COLOR))
  return { t, r, g, b }
end

-- Advances the key pair so that a[1] <= t < b[1] (keys only move forward).
local function keys_for(t)
  if key_at < 0 then
    key_at, key_a, key_b = 0, key(0), key(1)
  end
  while t >= key_b[1] and key_at + 2 < K do
    key_at = key_at + 1
    key_a, key_b = key_b, key(key_at + 1)
  end
  return key_a, key_b
end

-- Cubic Hermite position, velocity and acceleration, same formula as show-core.
-- The acceleration is fed forward: without it ArduPilot's position shaping
-- starts every move late (measured in SITL: about half a second).
local function posvel(t)
  local a, b = keys_for(t)
  local h = b[1] - a[1]
  if h <= 0 then
    return b[2], b[3], b[4], b[5], b[6], b[7], 0, 0, 0
  end
  local s = (t - a[1]) / h
  if s < 0 then s = 0 elseif s > 1 then s = 1 end
  local s2, s3 = s * s, s * s * s
  local h00, h10, h01, h11 = 2 * s3 - 3 * s2 + 1, s3 - 2 * s2 + s, -2 * s3 + 3 * s2, s3 - s2
  local d00, d10, d01, d11 = (6 * s2 - 6 * s) / h, 3 * s2 - 4 * s + 1, (6 * s - 6 * s2) / h, 3 * s2 - 2 * s
  local hh = h * h
  local e00, e10, e01, e11 = (12 * s - 6) / hh, (6 * s - 4) / h, (6 - 12 * s) / hh, (6 * s - 2) / h
  local p, v, q = {}, {}, {}
  for k = 1, 3 do
    p[k] = h00 * a[k + 1] + h10 * h * a[k + 4] + h01 * b[k + 1] + h11 * h * b[k + 4]
    v[k] = d00 * a[k + 1] + d10 * a[k + 4] + d01 * b[k + 1] + d11 * b[k + 4]
    q[k] = e00 * a[k + 1] + e10 * a[k + 4] + e01 * b[k + 1] + e11 * b[k + 4]
  end
  return p[1], p[2], p[3], v[1], v[2], v[3], q[1], q[2], q[3]
end

local function rgb(t)
  if C == 0 then
    return 0, 0, 0
  end
  if col_at < 0 then
    col_at, col_a = 0, color(0)
    col_b = C > 1 and color(1) or col_a
  end
  while col_at + 1 < C and t >= col_b[1] do
    col_at = col_at + 1
    col_a = col_b
    col_b = col_at + 1 < C and color(col_at + 1) or col_b
  end
  local h = col_b[1] - col_a[1]
  local s = 0
  if h > 0 then
    s = (t - col_a[1]) / h
    if s < 0 then s = 0 elseif s > 1 then s = 1 end
  elseif t >= col_b[1] then
    s = 1
  end
  local function mix(k)
    return math.floor(col_a[k] + (col_b[k] - col_a[k]) * s + 0.5)
  end
  return mix(2), mix(3), mix(4)
end

-- Show frame (x right of the audience, y away, z up) to north/east.
local function north_east(x, y)
  return y * heading_cos - x * heading_sin, y * heading_sin + x * heading_cos
end

-- Milliseconds since the start time, or nil before a valid GPS time exists.
local function show_ms()
  local inst = gps:primary_sensor()
  if gps:status(inst) < gps.GPS_OK_FIX_3D then
    return nil
  end
  local week = gps:time_week(inst)
  -- The GPS reports a few times a second; carry its time forward from the
  -- last fix, as ArduPilot does for SYSTEM_TIME (which the station's clock
  -- follows). Without this the track ran about 0.1 s late in SITL.
  local tow = gps:time_week_ms(inst):toint() + (millis() - gps:last_fix_time_ms(inst)):toint()
  local sw = math.floor(param:get("SHOW_WEEK"))
  local start = math.floor(param:get("SHOW_TOW_S")) * 1000 + math.floor(param:get("SHOW_TOW_MS"))
  if sw <= 0 or week < sw - 1 or week > sw + 1 then
    return nil
  end
  return (week - sw) * 604800000 + (tow - start)
end

local function pad_check()
  local here = ahrs:get_location()
  if not here then
    return STATE.NO_POSITION
  end
  local k0 = key(0)
  local n, e = north_east(k0[2], k0[3])
  local pad = anchor:copy()
  pad:offset(n, e)
  if here:get_distance(pad) > param:get("SHOW_PAD_M") then
    return STATE.WRONG_PAD
  end
  return STATE.READY
end

local target_pos, target_vel, target_acc = Vector3f(), Vector3f(), Vector3f()
local origin_n, origin_e, home_d

local function follow(t)
  if not origin_n then
    local origin, home = ahrs:get_origin(), ahrs:get_home()
    if not origin then
      return
    end
    local a = origin:get_distance_NED(anchor)
    origin_n, origin_e = a:x(), a:y()
    home_d = origin:get_distance_NED(home):z()
  end
  local x, y, z, vx, vy, vz, ax, ay, az = posvel(t)
  local n, e = north_east(x, y)
  local vn, ve = north_east(vx, vy)
  local an, ae = north_east(ax, ay)
  target_pos:x(origin_n + n)
  target_pos:y(origin_e + e)
  target_pos:z(home_d - z)
  target_vel:x(vn)
  target_vel:y(ve)
  target_vel:z(-vz)
  target_acc:x(an)
  target_acc:y(ae)
  target_acc:z(-az)
  vehicle:set_target_posvelaccel_NED(target_pos, target_vel, target_acc, false, 0, false, 0, false)
end

-- Disarms a drone that is in LAND, on the ground and still armed. Never in any
-- other mode: a pilot or a failsafe that took over keeps the vehicle.
local function ground_guard(now)
  if not arming:is_armed() or vehicle:get_mode() ~= MODE_LAND then
    still_since = nil
    return
  end
  local here, home, vel = ahrs:get_location(), ahrs:get_home(), ahrs:get_velocity_NED()
  if not (here and home and vel) or here:alt() - home:alt() > GROUND_CM or math.abs(vel:z()) > 0.3 then
    still_since = nil
    return
  end
  still_since = still_since or now
  if now - still_since >= GROUND_STILL_MS then
    gcs:send_text(4, "Show: landed but still armed, disarming")
    arming:disarm()
    still_since = nil
  end
end

local function update()
  local now = millis():toint()
  if state == STATE.BOOT or state == STATE.NO_FILE then
    if now >= next_try_ms then
      next_try_ms = now + 5000
      set_state(open_file())
    end
    return update, PERIOD_MS
  end
  if state < 0 and state ~= STATE.WRONG_PAD and state ~= STATE.NO_POSITION then
    return update, 1000
  end
  if state == STATE.DONE or state == STATE.ABORTED then
    ground_guard(now)
    return update, 500
  end
  if state == STATE.TAKEN_OVER then
    return update, 1000
  end

  local cmd = math.floor(param:get("SHOW_CMD"))
  local armed = arming:is_armed()
  if cmd == 2 then
    if armed then
      vehicle:set_mode(MODE_LAND)
    end
    set_state(STATE.ABORTED)
    return update, PERIOD_MS
  end

  if state == STATE.FILE_OK or state == STATE.READY or state == STATE.WRONG_PAD or state == STATE.NO_POSITION then
    if not armed then
      set_state(pad_check())
    end
    if state ~= STATE.READY or cmd ~= 1 or param:get("SHOW_AUTH") ~= 1 then
      return update, PERIOD_MS
    end
  end

  local ms = show_ms()
  if not ms then
    return update, PERIOD_MS
  end
  local t = ms / 1000

  if state == STATE.READY and t >= -5 then
    set_state(STATE.ARMING)
  end
  if state == STATE.ARMING then
    if t > 1 and not armed then
      -- Too late: joining a show in progress is not safe.
      set_state(STATE.ABORTED)
      return update, PERIOD_MS
    end
    if vehicle:get_mode() ~= MODE_GUIDED then
      vehicle:set_mode(MODE_GUIDED)
    elseif not armed then
      arming:arm()
    elseif t >= -TAKEOFF_LEAD_S then
      vehicle:start_takeoff(param:get("SHOW_TKOFF_M"))
      set_state(STATE.FLYING)
    end
    return update, PERIOD_MS
  end

  if state == STATE.FLYING then
    if vehicle:get_mode() ~= MODE_GUIDED then
      -- The pilot or a failsafe changed mode: never fight it.
      set_state(STATE.TAKEN_OVER)
      return update, PERIOD_MS
    end
    local r, g, b = rgb(t)
    notify:handle_rgb(r, g, b, 0)
    if t >= duration then
      vehicle:set_mode(MODE_LAND)
      set_state(STATE.DONE)
      return update, PERIOD_MS
    end
    local home = ahrs:get_home()
    local here = ahrs:get_location()
    -- Before time 0 the takeoff command alone lifts the drone.
    if t >= 0 and (here and home and (here:alt() - home:alt()) > FOLLOW_FROM_CM or key_at >= 0) then
      follow(t)
    end
  end
  return update, PERIOD_MS
end

return update, 1000

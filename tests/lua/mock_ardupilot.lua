-- A scripted stand-in for the ArduPilot Lua bindings that show_player.lua
-- uses. It is NOT ArduPilot: the vehicle obeys every command instantly. It
-- exists to check the file format, the 32-bit arithmetic and the control
-- flow of the player against the engine's own evaluation.
--
-- usage: lua32 mock_ardupilot.lua <player.lua> <show.dstr> <start_s> <end_s>

local player, file, t0, t1 = arg[1], arg[2], tonumber(arg[3]), tonumber(arg[4])

local now_ms = 0
-- uint32_t userdata: toint() and subtraction, as in ArduPilot's bindings.
local U32mt = {}
local function U32(v) return setmetatable({ v = v, toint = function() return v end }, U32mt) end
U32mt.__sub = function(a, b) return U32(a.v - b.v) end
function millis() return U32(now_ms) end

local params = {}
param = {
  add_table = function(_, key, prefix, n) params._prefix = prefix return true end,
  add_param = function(_, key, i, name, default) params[params._prefix .. name] = default return true end,
  get = function(_, name) return params[name] end,
  set = function(_, name, v) params[name] = v return true end,
}

local function new_loc(lat, lng, alt)
  local l = { _lat = lat or 0, _lng = lng or 0, _alt = alt or 0 }
  local R = 6378137.0
  function l:lat(v) if v then self._lat = v else return self._lat end end
  function l:lng(v) if v then self._lng = v else return self._lng end end
  function l:alt(v) if v then self._alt = v else return self._alt end end
  function l:copy() return new_loc(self._lat, self._lng, self._alt) end
  function l:offset(n, e)
    self._lat = self._lat + math.floor(n / R * 180 / math.pi * 1e7 + 0.5)
    self._lng = self._lng + math.floor(e / (R * math.cos(math.rad(self._lat / 1e7))) * 180 / math.pi * 1e7 + 0.5)
  end
  function l:get_distance_NED(o)
    local n = (o._lat - self._lat) / 1e7 * math.pi / 180 * R
    local e = (o._lng - self._lng) / 1e7 * math.pi / 180 * R * math.cos(math.rad(self._lat / 1e7))
    local v = Vector3f()
    v:x(n) v:y(e) v:z((self._alt - o._alt) / 100)
    return v
  end
  function l:get_distance(o)
    local d = self:get_distance_NED(o)
    return math.sqrt(d:x() ^ 2 + d:y() ^ 2)
  end
  return l
end
Location = function() return new_loc() end

function Vector3f()
  local v = { _x = 0, _y = 0, _z = 0 }
  function v:x(a) if a then self._x = a else return self._x end end
  function v:y(a) if a then self._y = a else return self._y end end
  function v:z(a) if a then self._z = a else return self._z end end
  return v
end

-- The show file's anchor; the EKF origin is put 40 m away from it, as a
-- vehicle booted near the pads would have it.
local h = assert(io.open(file, "rb")):read(40 + 28)
local _, _, _, _, _, _, lat, lon, hdg = string.unpack("<I2I2i4i4i4fi4i4f", h, 5)
local x0, y0 = string.unpack("<ff", h, 45)

-- The vehicle: sits on the pad until it takes off, then is wherever it is told.
local origin = new_loc(lat, lon, 0)
origin:offset(-30, 25)
local home = origin:copy()
local veh = { mode = 0, armed = false, n = 0, e = 0, d = 0 }

gps = {
  GPS_OK_FIX_3D = 3,
  primary_sensor = function() return 0 end,
  status = function() return 3 end,
  time_week = function() return 2400 end,
  -- A 5 Hz receiver: the time of the last fix, and when it arrived.
  time_week_ms = function() return U32(100000000 + now_ms - now_ms % 200) end,
  last_fix_time_ms = function() return U32(now_ms - now_ms % 200) end,
}
ahrs = {
  get_origin = function() return origin end,
  get_home = function() return home end,
  get_velocity_NED = function()
    local v = Vector3f()
    v:x(veh.vn or 0) v:y(veh.ve or 0) v:z(veh.vd or 0)
    return v
  end,
  get_location = function()
    local l = origin:copy()
    l:offset(veh.n, veh.e)
    l:alt(math.floor(-veh.d * 100))
    return l
  end,
}
arming = {
  is_armed = function() return veh.armed end,
  arm = function() veh.armed = true return true end,
  disarm = function() veh.armed = false return true end,
}
vehicle = {
  get_mode = function() return veh.mode end,
  set_mode = function(_, m) veh.mode = m return true end,
  start_takeoff = function(_, alt) veh.d = -alt return true end,
  set_target_posvelaccel_NED = function(_, p, v, a, use_yaw, yaw, use_rate, rate, relative)
    assert(use_yaw == false and use_rate == false and relative == false, "yaw must stay free")
    veh.n, veh.e, veh.d = p:x(), p:y(), p:z()
    veh.vn, veh.ve, veh.vd = v:x(), v:y(), v:z()
    veh.an, veh.ae, veh.ad = a:x(), a:y(), a:z()
    veh.set = true
    return true
  end,
}
local led = { 0, 0, 0 }
notify = { handle_rgb = function(_, r, g, b) led = { r, g, b } end }
gcs = { send_text = function(_, sev, text) io.stderr:write(text, "\n") end }

-- The file goes where the player looks for it.
local src = assert(io.open(file, "rb")):read("a")
local dst = assert(io.open("show.dstr", "wb"))
dst:write(src)
dst:close()

-- ArduPilot's base library has no dofile; load the chunk as the vehicle does.
local code = assert(io.open(player, "rb")):read("a")
local update, delay = assert(load(code, "@show_player.lua", "t"))()

-- Put the vehicle on its pad: the first key, converted with the same anchor.
local function run_until(ms)
  while now_ms < ms do
    update, delay = update()
    now_ms = now_ms + delay
  end
end
run_until(2000)
assert(params.SHOW_STATE == 1 or params.SHOW_STATE == -4, "state after load " .. tostring(params.SHOW_STATE))
io.stdout:write(string.format("state %d\n", params.SHOW_STATE))
-- Move onto the pad the player expects (the harness reads it back from the file).
local x, y = x0, y0
local r = math.rad(hdg)
local anchor = new_loc(lat, lon, 0)
local an = origin:get_distance_NED(anchor)
veh.n = an:x() + y * math.cos(r) - x * math.sin(r)
veh.e = an:y() + y * math.sin(r) + x * math.cos(r)
run_until(now_ms + 200)
io.stdout:write(string.format("state %d\n", params.SHOW_STATE))

-- Authorize and start 10 s from now.
local start = 100000000 + now_ms + 10000
params.SHOW_WEEK, params.SHOW_TOW_S, params.SHOW_TOW_MS = 2400, start // 1000, start % 1000
params.SHOW_AUTH, params.SHOW_CMD = 1, 1
local start_ms = now_ms + 10000

-- Log commanded positions back in the show frame, every 0.5 s.
local next_log = start_ms + math.floor(t0 * 1000)
while now_ms < start_ms + t1 * 1000 do
  update, delay = update()
  now_ms = now_ms + delay
  if now_ms >= next_log and veh.set then
    next_log = next_log + 500
    local n, e = veh.n - an:x(), veh.e - an:y()
    local sx = e * math.cos(r) - n * math.sin(r)
    local sy = n * math.cos(r) + e * math.sin(r)
    io.stdout:write(string.format("pos %.3f %.4f %.4f %.4f %d %d %d\n",
      (now_ms - start_ms) / 1000, sx, sy, -veh.d, led[1], led[2], led[3]))
  end
end
io.stdout:write(string.format("state %d mode %d\n", params.SHOW_STATE, veh.mode))

-- ArduCopter's land detector can miss a landing (wind, GPS drift). Hovering
-- in LAND the player must leave the motors alone; still on the ground, it
-- disarms after a few seconds.
veh.vn, veh.ve, veh.vd = 0, 0, 0
veh.d = -2
run_until(now_ms + 8000)
io.stdout:write(string.format("hover armed %s\n", tostring(veh.armed)))
veh.d = 0
run_until(now_ms + 8000)
io.stdout:write(string.format("ground armed %s\n", tostring(veh.armed)))

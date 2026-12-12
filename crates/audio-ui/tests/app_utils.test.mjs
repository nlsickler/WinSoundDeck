import test from "node:test";
import assert from "node:assert/strict";

import {
  DEFAULT_APP_ICON_URL,
  appDisplayName,
  appIdFor,
  applyAppIcon,
  endpointRoleRank,
  groupSessionsByApp,
  loopbacksForSession,
  matchesAppSearch,
  sortEndpointsByRoleAndName,
  stateBadgeFor,
} from "../ui/app_utils.js";

test("appIdFor uses PID when running and app_key when offline", () => {
  assert.equal(appIdFor({ pid: 4242, app_key: "c:\\app.exe" }), "4242");
  assert.equal(appIdFor({ pid: 0, app_key: "c:\\app.exe" }), "c:\\app.exe");
  assert.equal(appIdFor({ pid: 0, app_key: "" }), "0");
});

test("appDisplayName falls back through display_name, root_exe_name, exe_name, and PID", () => {
  assert.equal(
    appDisplayName({ display_name: "Spotify", root_exe_name: "Spotify.exe", exe_name: "sp.exe", pid: 10 }),
    "Spotify"
  );
  assert.equal(
    appDisplayName({ display_name: "", root_exe_name: "Discord.exe", exe_name: "d.exe", pid: 10 }),
    "Discord.exe"
  );
  assert.equal(
    appDisplayName({ display_name: "", root_exe_name: "", exe_name: "helper.exe", pid: 10 }),
    "helper.exe"
  );
  assert.equal(appDisplayName({ pid: 99 }), "PID 99");
});

test("stateBadgeFor distinguishes Playing, Idle, and Offline", () => {
  assert.equal(stateBadgeFor({ is_active: true, pid: 12 }).variant, "playing");
  assert.equal(stateBadgeFor({ is_active: false, pid: 12 }).variant, "idle");
  assert.equal(stateBadgeFor({ is_active: false, pid: 0 }).variant, "offline");
});

test("groupSessionsByApp groups multi-PID sessions and promotes active session as primary", () => {
  const groups = groupSessionsByApp([
    { pid: 100, app_key: "C:\\Vivaldi.exe", is_active: false },
    { pid: 101, app_key: "c:\\vivaldi.exe", is_active: true },
    { pid: 200, app_key: "C:\\Slack.exe", is_active: false },
  ]);

  assert.equal(groups.length, 2);
  assert.equal(groups[0].sessions.length, 2);
  assert.equal(groups[0].primary.pid, 101);
  assert.equal(groups[1].sessions.length, 1);
  assert.equal(groups[1].primary.pid, 200);
});

test("sortEndpointsByRoleAndName orders Multimedia default, Comms default, then alpha", () => {
  const sorted = sortEndpointsByRoleAndName([
    { id: "3", friendly_name: "Speakers", is_default_multimedia: false, is_default_communications: false },
    { id: "2", friendly_name: "Zebra Headset", is_default_multimedia: false, is_default_communications: true },
    { id: "1", friendly_name: "Alpha Mic", is_default_multimedia: false, is_default_communications: false },
    { id: "4", friendly_name: "Monitor", is_default_multimedia: true, is_default_communications: false },
  ]);

  assert.equal(endpointRoleRank(sorted[0]), 0);
  assert.deepEqual(
    sorted.map((e) => e.id),
    ["4", "2", "1", "3"]
  );
});

test("loopbacksForSession matches by pid when live or app_key when offline", () => {
  const loopbacks = [
    { pid: 42, app_key: "c:\\a.exe", target_endpoint_id: "ep-1" },
    { pid: 0, app_key: "c:\\b.exe", target_endpoint_id: "ep-2" },
  ];

  assert.deepEqual(
    loopbacksForSession(loopbacks, { pid: 42, app_key: "c:\\a.exe" }).map((l) => l.target_endpoint_id),
    ["ep-1"]
  );
  assert.deepEqual(
    loopbacksForSession(loopbacks, { pid: 0, app_key: "c:\\b.exe" }).map((l) => l.target_endpoint_id),
    ["ep-2"]
  );
});

test("matchesAppSearch matches case-insensitively across display and exe names", () => {
  const session = { display_name: "Vivaldi", root_exe_name: "vivaldi.exe", exe_name: "vivaldi_helper.exe" };
  assert.equal(matchesAppSearch(session, ""), true);
  assert.equal(matchesAppSearch(session, "  VIV "), true);
  assert.equal(matchesAppSearch(session, "helper"), true);
  assert.equal(matchesAppSearch(session, "spotify"), false);
});

test("applyAppIcon sets default icon and falls back on onerror", () => {
  const classes = new Set(["collapsed"]);
  const img = {
    dataset: {},
    src: "",
    onerror: null,
    classList: {
      add: (c) => classes.add(c),
      remove: (c) => classes.delete(c),
    },
  };

  applyAppIcon(img, "", false);
  assert.equal(classes.has("collapsed"), true);

  applyAppIcon(img, "data:image/png;base64,abc", true);
  assert.equal(classes.has("collapsed"), false);
  assert.equal(img.src, "data:image/png;base64,abc");

  img.onerror();
  assert.equal(img.src, DEFAULT_APP_ICON_URL);
});

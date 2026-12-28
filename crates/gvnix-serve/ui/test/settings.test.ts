import test from "node:test";
import assert from "node:assert/strict";
import { found, matches, shown, typed, type Setting } from "../src/settingsTree.ts";

const port: Setting = { key: "server.port", branch: "server", title: "Port", doc: "The number in the address.", words: "taken conflict 8090", kind: { type: "int", min: 1024, max: 65535, unit: "" }, default: 8090, value: 9000, changed: true };
const theme: Setting = { key: "page.theme", branch: "page", title: "Colours", doc: "Light or dark.", words: "theme", kind: { type: "choice", choices: [["dark", "Dark"]] }, default: "auto", value: "auto", changed: false };
const branches = [
  { id: "page", title: "Page" },
  { id: "server", title: "Server" },
];

test("a setting is found by any words about it", () => {
  for (const q of ["", "PORT", "taken", "server.port", "address number", "8090", " server  conflict "]) assert.ok(matches(port, "Server", q), q);
  assert.ok(!matches(port, "Server", "port colours"));
  assert.deepEqual(found(branches, [port, theme], "dark", false).map((b) => b.branch.id), ["page"]);
  assert.deepEqual(found(branches, [port, theme], "", true).map((b) => b.settings[0].key), ["server.port"]);
  assert.equal(found(branches, [port, theme], "", false).length, 2);
});

test("what is typed becomes a value", () => {
  assert.equal(typed(port.kind, " 8123 "), 8123);
  for (const bad of ["", "80", "70000", "8e3", "-1", "x"]) assert.equal(typed(port.kind, bad), null, bad);
  assert.deepEqual(typed({ type: "folders" }, "~/a\n\n /b \n"), ["~/a", "/b"]);
  assert.equal(shown({ type: "folders" }, ["~/a", "/b"]), "~/a\n/b");
});

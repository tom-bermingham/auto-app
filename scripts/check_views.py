"""Check Regional Operations, history, scoped chat and mobile approvals.

Usage: python scripts/check_views.py <auto binary> [path to Chromium]
Requires the Playwright Python package and Chromium. The test creates and
destroys an isolated local host and uses only its bundled offline example.
"""
import os
from datetime import datetime, timezone
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import time
import uuid

from playwright.sync_api import sync_playwright, expect


def exercise(page, url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(url)

    def button(label):
        return page.get_by_role("button", name=label, exact=True).first

    button("Lease offers").click()
    button("Views · 1").click()
    button("Regional Operations").click()
    rows = page.locator("tbody tr")
    expect(rows).to_have_count(6)
    page.locator(".v-bars button").filter(has_text="NYC").click()
    expect(rows).to_have_count(3)
    # This fixture has fixed synthetic expiry dates. Its live highlights change with time.
    now = datetime.now(timezone.utc)
    due = [datetime.fromisoformat(d + "T23:59:59+00:00") for d in ("2026-12-18","2026-12-28","2026-12-01")]
    expected = sum(0 <= (d - now).total_seconds() <= 3 * 86400 for d in due)
    expect(page.locator(".v-soon")).to_have_count(expected)

    page.set_viewport_size({"width": 390, "height": 844})
    expect(page.locator(".v-mobile")).to_be_visible()
    expect(page.locator("canvas")).to_have_count(0)
    expect(rows).to_have_count(6)
    page.locator(".v-bars button").filter(has_text="NYC").click()
    expect(rows).to_have_count(3)
    page.get_by_title("5", exact=True).first.click()
    button("Ask AUTO").click()
    expect(page.get_by_label("Question")).to_have_value("Why was row 5 excluded?")
    button("Ask AUTO").click()
    expect(page.locator("form p[aria-live]")).to_contain_text("expired")
    button("History").click()
    page.locator(".v-entry").first.click()
    back = page.get_by_text("Back to now", exact=False)
    expect(back).to_be_visible()
    expect(rows).to_have_count(6)
    back.click()

    # Only the initial activation and producer run use the operator API.
    # Review, submission, history and navigation all exercise actual controls.
    api = page.request
    origin = url.split("/#")[0]
    me = api.get(origin + "/api/auth/me").json()

    def request(path, body=None, status=None):
        headers = {"Origin": origin, "X-CSRF-Token": me["csrf_token"],
                   "Idempotency-Key": str(uuid.uuid4())}
        full = origin + "/api/v2/" + path
        response = (api.get(full, headers=headers) if body is None
                    else api.post(full, headers=headers, data=body))
        if status is not None:
            assert response.status == status, (path, response.status)
            return
        assert response.ok, (path, response.status, response.text()[:250])
        return response.json()

    project = request("projects")["projects"][0]["id"]
    root = "projects/" + project + "/"
    graph = request(root + "snapshot")
    source = next(b for b in graph["boxes"] if b["app_id"] == "asset_table")
    view = graph["views"][0]
    path = root + "views/" + view["id"] + "/query"
    result = request(path, {"selection": {"market": "NYC"}})
    assert result["count"] == 3 and result["total"] == 6
    definition = dict(view["definition"], row_id="2", row_key="id")
    request(root + "views", {"id": view["id"], "definition": definition,
            "expected_revision": view["revision"], "name": view["name"],
            "expected_head": graph["head"]})
    assert request(path, {})["rows"][0]["model"] == "QX65"
    past = request(path, {"at": graph["cursor"]})
    assert past["definition"] == view["definition"] and past["read_only"]
    assert len(past["rows"]) == 6
    request(root + "views", {"id": view["id"], "definition": definition,
            "name": view["name"], "expected_revision": view["revision"]}, 409)
    request(root + "views", {"definition": dict(definition, items=[{"kind": "unknown"}]),
            "name": "Unsupported"}, 422)
    state = request(root + "state")
    request(root + "state", {"paused": False, "version": state["version"]})
    request(root + "boxes/" + source["id"] + "/runs", {})
    for _ in range(100):
        runs = request(root + "snapshot")["executions"]
        pending = next((e["id"] for e in runs if e["state"] == "waiting_human"), None)
        if pending:
            break
        time.sleep(0.1)
    assert pending, "No review appeared"
    page.goto(origin + "/?project=" + project + "&review=" + pending)
    expect(page.locator(".v-mobile")).to_contain_text("QX60")
    button("Approve").click()
    expect(page.get_by_text("No pending decisions.")).to_be_visible()
    assert not errors, errors
    # Compare a past delivery with its current source. An intervening failure
    # must leave a gap in the derived series.
    river = request("projects", {"name": "River", "example": "river-levels"})
    root = "projects/" + river["id"] + "/"
    graph = request(root + "snapshot")
    boxes = {b["name"]: b["id"] for b in graph["boxes"]}
    edge = next(e["id"] for e in graph["edges"] if e["source_box_id"] == boxes["Gauge readings"])
    state = request(root + "state")
    request(root + "state", {"paused": False, "version": state["version"]})

    def run_and_wait(source, target, expected):
        previous = {e["id"] for e in request(root + "snapshot")["executions"]}
        request(root + "boxes/" + boxes[source] + "/runs", {})
        for _ in range(150):
            snapshot = request(root + "snapshot")
            if any(e["box_id"] == boxes[target] and e["id"] not in previous
                   and e["state"] == expected for e in snapshot["executions"]):
                return snapshot["cursor"]
            time.sleep(0.08)
        raise TimeoutError("No result from " + target)

    run_and_wait("Stations", "Stations", "succeeded")
    success = run_and_wait("Gauge readings", "River feed", "succeeded")
    failure = run_and_wait("Gauge readings", "Convert", "failed")
    recovery = run_and_wait("Gauge readings", "River feed", "succeeded")
    wire = {"edge": edge, "row_key": "station", "row_id": "207",
            "items": [{"kind": "text", "format": "line", "field": "cm"}]}
    for cursor, value in [(success, 92), (failure, "offline"), (recovery, 96)]:
        point = request(root + "inspect", {"at": cursor, "definition": wire})
        assert point["rows"][0]["cm"] == value
    assert point["trend"] == [92, "offline", 96]
    converted = {"box": boxes["Convert"], "row_key": "name", "row_id": "Mill Bridge",
                 "items": [{"kind": "text", "format": "line", "field": "m"}]}
    series = request(root + "inspect", {"definition": converted})
    assert series["trend"] == [0.92, None, 0.96]


def main():
    executable = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/auto").resolve())
    env = {k: v for k, v in os.environ.items() if not k.startswith("AUTO_")}
    with tempfile.TemporaryDirectory() as root:
        with tempfile.TemporaryFile() as log:
            process = subprocess.Popen([executable, "--data-dir", root, "serve", "--listen",
                                        "127.0.0.1:0"], env=env, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            try:
                for _ in range(240):
                    log.seek(0)
                    match = re.search(rb"Open (http://127\.0\.0\.1:\d+/#bootstrap=[\w-]+)", log.read())
                    if match:
                        break
                    if process.poll() is not None:
                        raise RuntimeError("AUTO exited before local boot")
                    time.sleep(0.05)
                else:
                    raise TimeoutError("No local editor URL")
                with sync_playwright() as pw:
                    browser = pw.chromium.launch(
                        executable_path=sys.argv[2] if len(sys.argv) > 2 else None,
                        args=["--enable-unsafe-swiftshader"])
                    page = browser.new_page(viewport={"width": 1280, "height": 800})
                    page.set_default_timeout(10000)
                    exercise(page, match[1].decode("ascii"))
                    browser.close()
                print("Regional Operations, historical queries and mobile review passed.")
            finally:
                process.terminate()
                try:
                    process.wait(timeout=8)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


if __name__ == "__main__":
    main()

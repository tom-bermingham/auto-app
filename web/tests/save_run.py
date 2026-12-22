"""Run python web/tests/save_run.py path/to/auto after installing Playwright and Chromium."""
import re
from os import environ
from sys import argv

from studio import expect, standalone, sync_playwright


def save_and_run(page):
    def button(name):
        return page.get_by_role("button", name=name, exact=True).first

    def inspect(name):
        page.get_by_title("Find a tool", exact=True).first.click()
        page.locator(".pop-panel button.row").filter(has_text=re.compile("^"+name)).first.click()
        page.get_by_title("Edit tool").click()
        expect(page.locator(".inspector").get_by_label("Name", exact=True)).to_have_value(name)

    button("River levels").click()
    for label in ["Stations", "Gauge readings"]:
        inspect(label)
        page.locator(".inspector footer button.primary").click()
        page.locator(".instrument.chosen .fine").wait_for()
        page.keyboard.press("Escape")
    inspect("Convert")
    page.locator(".instrument.chosen .fine").wait_for()
    expr = page.locator(".inspector textarea:visible").first
    expr.fill(expr.input_value() + " | .")
    button("Preview result").click()
    expect(page.locator(".inspector pre").first).to_contain_text("0.92")

    def mutation(r):
        return r.url.endswith("/save-and-run") and r.request.method == "POST"

    with page.expect_response(mutation) as reply:
        button("Save & run").click()
    assert reply.value.status == 202, reply.value.text()
    expect(button("Run")).to_be_visible()

    # A stale resubmission with its own identity must not admit another execution.
    sent = reply.value.request
    headers = sent.all_headers()
    stale = page.request.post(sent.url, data=sent.post_data, headers={
        "X-CSRF-Token": headers["x-csrf-token"],
        "Idempotency-Key": "stale-preview",
        "Content-Type": "application/json",
    })
    assert stale.status == 409, stale.text()


if __name__ == "__main__":
    with standalone(argv[1]) as url, sync_playwright() as p:
        browser = p.chromium.launch(executable_path=environ.get("CHROMIUM"))
        page = browser.new_page()
        page.goto(url)
        save_and_run(page)
        browser.close()

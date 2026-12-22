"""Smoke the built browser client with a fresh local host and a real CSV.

Install Playwright for Python and its Chromium build. From the repository root
run python web/tests/studio.py path/to/auto. Set CHROMIUM to choose a browser.
"""
from contextlib import contextmanager
from os import environ
from pathlib import Path
from subprocess import Popen, PIPE, DEVNULL
from sys import argv
from tempfile import TemporaryDirectory

from playwright.sync_api import expect, sync_playwright


@contextmanager
def standalone(binary):
    with TemporaryDirectory(prefix="auto-ui-") as home:
        args = [str(Path(binary).resolve()), "--data-dir", home,
                "serve", "--listen", "127.0.0.1:0"]
        host = Popen(args, stdin=DEVNULL, stdout=PIPE, text=True)
        try:
            for line in host.stdout:
                if line.startswith("Open ") and "#bootstrap=" in line:
                    yield line.split(" ", 1)[1].strip()
                    return
            raise RuntimeError("AUTO exited before producing a private session URL")
        finally:
            host.terminate()
            host.wait(timeout=15)


def studio(page):
    button = lambda name: page.get_by_role("button", name=name, exact=True).first
    expect(page.get_by_role("heading", name="What should happen here?")).to_be_visible()
    assert "bootstrap" not in page.url
    page.locator(".ask input[type=file]").set_input_files(
        Path(__file__).resolve().parents[2] / "examples" / "leases.csv"
    )
    expect(page.locator(".sampleSheet tr")).to_have_count(7)
    question = page.get_by_label("Ask AUTO", exact=True)
    page.get_by_label("Assistant route").select_option("offline")
    question.fill("Prepare current New York leases every weekday.")
    question.press("Enter")
    button("The state").click()
    expect(page.locator('[data-disposition="Included"]')).to_have_count(3)
    expect(page.locator('[data-disposition="Held"]')).to_have_count(1)
    button("Save as draft").click()
    button("Back to now").wait_for()
    question.fill("Make a Regional Operations view and group by region")
    question.press("Enter")
    button("Save as draft").click()
    expect(page.get_by_text("Views · 1", exact=True)).to_be_visible()
    button("Review draft").first.click()
    page.get_by_role("dialog", name="History").get_by_role("button", name="Review draft").click()
    button("Apply draft").click()
    expect(page.get_by_title("Pause or enable project")).to_have_count(0)
    page.get_by_title("Previous change").click()
    button("Back to now").click()
    expect(page.get_by_title("Pause or enable project")).to_have_count(0)


if __name__ == "__main__":
    with standalone(argv[1]) as url, sync_playwright() as p:
        browser = p.chromium.launch(executable_path=environ.get("CHROMIUM"))
        page = browser.new_page()
        errors = []
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.goto(url)
        studio(page)
        assert not errors, errors
        browser.close()

"""Two isolated browser sessions, presence and thread access."""
from os import environ
from sys import argv
from uuid import uuid4
from studio import standalone, sync_playwright, expect


def collaborate(browser, ticket):
    owner = browser.new_page(viewport={"width": 1280, "height": 800})
    guest = browser.new_page(viewport={"width": 1180, "height": 810})
    origin = ticket.split("/#")[0]
    owner.goto(ticket)
    owner.get_by_role("button", name="River levels", exact=True).first.click()
    owner.get_by_title("Project brief").wait_for(timeout=10000)
    token = owner.request.get(origin+"/api/auth/me").json()["csrf_token"]

    def req(page, route, method="GET", body=None, expect_codes=(200, 201, 204)):
        headers = {"Origin": origin, "Idempotency-Key": str(uuid4())}
        if page == owner:
            headers["X-CSRF-Token"] = token
        res = page.request.fetch(origin+"/api/v2/"+route, headers=headers, method=method, data=body)
        assert res.status in expect_codes, (route, res.status)
        return res.json() if res.body() else None

    project = req(owner, "projects")["projects"][0]["id"]
    path = "projects/"+project+"/"
    user = {"username": "maya", "password": str(uuid4()), "role": "operator"}
    uid = req(owner, "users", "POST", user)["id"]
    req(owner, path+"grants", "PUT", dict(user_id=uid, role="operator"))
    guest.goto(origin)
    req(guest, "sessions", "POST", user)
    guest.goto(origin+"/projects/"+project+"/canvas")
    guest.reload()
    for page in (owner, guest):
        page.get_by_title("Collaborators", exact=True).click(timeout=12000)
    owner.get_by_text("Share my view", exact=True).click(timeout=5000)
    guest.locator(".collaborators button.row").first.click(timeout=10000)
    expect(guest.get_by_title("Collaborators", exact=True)).to_have_text("Following")
    guest.get_by_title("Collaborators", exact=True).click()
    guest.get_by_text("Return to my view", exact=True).click()
    print("PASS  distinct operators, collaborator discovery, camera sharing, follow and return")
    thread = req(owner, path+"threads", "POST", {"subject":"Draft notes"})["id"]
    address = path+"threads/"+thread
    req(guest, address, expect_codes=(403,404))
    req(owner, address+"/visibility", "PUT", {"visibility":"project"})
    assert req(guest, address)
    req(owner, path+"grants", "PUT", dict(user_id=uid, role=None))
    req(guest, address, expect_codes=(403,404))
    req(guest, path+"graph", expect_codes=(403,404))
    print("PASS  private thread hidden, explicit sharing, loss of access after revocation")


if __name__ == "__main__":
    with standalone(argv[1]) as url, sync_playwright() as p:
        browser = p.chromium.launch(executable_path=environ.get("CHROMIUM"),
                                    args=["--enable-unsafe-swiftshader"])
        try:
            collaborate(browser, url)
        finally:
            browser.close()

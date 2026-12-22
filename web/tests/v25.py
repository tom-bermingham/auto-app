"""Browser regression checks for the shipped local editor. Never send an AI request."""
import os
import re
import sys
import uuid
from pathlib import Path
from urllib.parse import urlsplit,parse_qs
from studio import standalone, expect, sync_playwright

def check(binary,browser,hosted):
    fake="sk-or-test-only-0a5a0a0a0a0a0a0a"
    os.environ.pop("OPENROUTER_API_KEY",None)
    if hosted:
        os.environ["OPENROUTER_API_KEY"]=fake
    with standalone(binary) as url:
        origin=url.split("/#")[0]
        pg=browser.new_page(viewport={"width":1280,"height":800},reduced_motion="reduce")
        pg.set_default_timeout(8000)
        errors=[]
        pg.on("pageerror",lambda e:errors.append(str(e)))
        pg.on("request",lambda req:errors.append(req.url) if not req.url.startswith((origin,"blob:","data:")) else None)
        def button(s):
            return pg.get_by_role("button",name=s,exact=True).first
        pg.goto(url)
        button("Inventory check").wait_for()
        expect(pg.get_by_label("Assistant route")).to_have_value("ember" if hosted else "offline")
        if hosted:
            button("River levels").click()
            pg.get_by_text("Gauge readings",exact=True).first.wait_for()
            field=pg.get_by_label("Ask AUTO",exact=True)
            field.fill("What is happening in this project?")
            field.press("Enter")
            card=pg.get_by_role("group",name="Permission to use a model")
            card.get_by_text("See what is sent first").click()
            expect(card).to_contain_text("Muse Ember 1.1")
            expect(card).to_contain_text("River levels")
            expect(card).to_contain_text("Gauge readings")
            assert fake not in pg.content()
            assert fake not in str(pg.request.get(origin+"/api/v2/assistant").json())
            card.get_by_text("Not now",exact=True).click()
            expect(card).to_have_count(0)
            assert not errors,errors
            pg.close()
            print("PASS  Ember selected, actual project context in consent, cancellation without dispatch")
            return
        pg.locator(".ask input[type=file]").set_input_files(Path(__file__).resolve().parents[2]/"examples/leases.csv")
        button("Filter rows").click()
        for field,values in (("market",["NYC","Albany"]),("status",["active"])):
            pg.locator(".v-lens .filter-rows").get_by_text("Filter rows").click()
            pg.get_by_label("Filter column").select_option(field)
            for label in values:
                pg.locator(".v-lens .filter-rows").get_by_role("button",name=label,exact=True).click()
            button("Apply filter").click()
            expect(pg.locator(".v-lens tbody tr")).to_have_count(4 if field=="market" else 3)
        expect(pg.locator(".v-lens tbody tr")).to_have_count(3)
        pg.get_by_label("View name",exact=True).fill("Active in New York")
        pg.locator(".v-lens").get_by_text("Save",exact=True).click()
        expect(pg.locator(".v-focus tbody tr")).to_have_count(3)
        expect(pg).to_have_url(re.compile("/views/"))
        pg.reload()
        expect(pg.locator(".v-focus tbody tr")).to_have_count(3)
        for id in ("1","2","3"):
            expect(pg.locator(".v-focus tbody").get_by_title(id,exact=True)).to_have_count(1)
        print("PASS  Manual two-condition filter and saved View reload")
        pg.get_by_title("Home",exact=True).first.click()
        button("Inventory check").click()
        button("Views · 1").click()
        button("Stock check").click()
        expect(pg.locator(".v-focus tbody tr")).to_have_count(2)
        live=pg.url
        pid=urlsplit(live).path.split("/")[2]
        api=pg.request
        root=origin+"/api/v2/projects/"+pid
        me=api.get(origin+"/api/auth/me").json()
        headers={"Origin":origin,"X-CSRF-Token":me["csrf_token"],"Idempotency-Key":str(uuid.uuid4())}
        loc=api.get(root+"/location?view=warehouse").json()
        assert loc["live"]==urlsplit(live).path,loc.keys()
        result=api.post(root+"/views/warehouse/query",data={"time":loc["time"],"at":loc["at"]},headers=headers)
        assert result.ok,result.text()
        data=result.json()
        assert sorted(part["rows"][0]["quantity"] for part in data["parts"])==[29,31],data.keys()
        bad=api.get(root+"/snapshot?at="+loc["at"]+"&time=1970-01-01T00:00:00Z")
        assert bad.status==422,bad.status
        pg.goto(origin+loc["frozen"])
        expect(pg.locator(".workroom.looking-back .v-focus tbody tr")).to_have_count(2)
        assert parse_qs(urlsplit(pg.url).query)==parse_qs(urlsplit(loc["frozen"]).query)
        pg.reload()
        expect(pg.locator(".v-focus tbody tr")).to_have_count(2)
        button("Back to now").click()
        expect(pg).to_have_url(live)
        print("PASS  Multiple sources, exact historical address, invalid time rejection and return to now")
        phone=browser.new_page(storage_state=pg.context.storage_state())
        phone.on("pageerror",lambda e:errors.append(str(e)))
        phone.set_viewport_size({"width":390,"height":844})
        phone.goto(origin+loc["frozen"])
        expect(phone.locator(".v-mobile tbody tr")).to_have_count(2)
        expect(phone.locator("canvas")).to_have_count(0)
        assert not phone.evaluate("performance.getEntriesByType('resource').some(r=>r.name.includes('/Studio-'))")
        assert not errors,errors
        print("PASS  Fresh phone deep link without the desktop canvas bundle")
        phone.close()
        pg.close()

if __name__=="__main__":
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get("CHROMIUM"),args=["--enable-unsafe-swiftshader"])
        try:
            for hosted in (True,False):
                check(sys.argv[1],browser,hosted)
        finally:
            browser.close()

"""Collect a 7-second browser render sample. Pass the executable as argument."""
import json
from os import environ
from sys import argv
from studio import standalone, sync_playwright

if __name__ == "__main__":
    with standalone(argv[1]) as url, sync_playwright() as p:
        args = ["--enable-unsafe-swiftshader"] if environ.get("SOFTWARE_GL") else []
        browser = p.chromium.launch(executable_path=environ.get("CHROMIUM"), args=args)
        page = browser.new_page(viewport={"width":1280, "height":800})
        errors=[]
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.goto(url.split("/#")[0]+"/bench.html")
        try:
            for _ in range(240):
                if errors or page.evaluate("!!window.result"):
                    break
                page.wait_for_timeout(200)
            result = page.evaluate("window.result")
            result["renderer"] = page.evaluate("""() => {
                const gl=document.querySelector('canvas').getContext('webgl2');
                const ext=gl.getExtension("WEBGL_debug_renderer_info");
                return gl.getParameter(ext ? ext.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
            }""")
            result.update(boxes=2000, connections=4000, pulses=200)
            assert result["glError"] == 0 and result["frames"] > 0
            print(json.dumps(result,indent=2))
        finally:
            browser.close()
            assert not errors, errors

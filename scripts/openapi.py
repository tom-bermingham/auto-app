"""Rebuild the public HTTP route index from registered axum routes."""
import re, json, pathlib
root=pathlib.Path(__file__).resolve().parents[1]
server=root/"crates/server/src"
paths={}
def add(path,verb):
    if not path.startswith("/") or path.startswith("/v1/") or path in ("/control/command","/bootstrap"):return
    names=re.findall(r":([a-z_]+)",path)
    path=re.sub(r":([a-z_]+)",r"{\1}",path)
    params=[dict(name=n,**{"in":"path"},required=True,schema={"type":"string"}) for n in names]
    key=path.split("/")[-1]
    async_run=key in ["runs","save-and-run"] and verb=="post"
    public=key=="openapi.json" or (key=="sessions" and verb=="post")
    if verb in ("put","post","delete") and not public:
        params.append({"in":"header","name":"Idempotency-Key","schema":{"type":"string","maxLength":256},"description":"Reuse with identical request bytes after a lost response."})
        params.append({"in":"header","name":"X-CSRF-Token","schema":{"type":"string"},"description":"Required for browser cookie writes."})
    if verb=="get" and key in ("brief","snapshot","graph","location","views","checkout","{slot}","revisions"):
        params.append({"in":"query","name":"at","schema":{"type":"string"},"description":"Cursor, named commit or timestamp."})
    if verb=="get" and key in ("location","graph","snapshot"):
        params.append({"in":"query","name":"time","schema":{"type":"string","format":"date-time"},"description":"Viewing time for the state cursor."})
    if key=="location":
        params.append({"in":"query","name":"view","schema":{"type":"string"}})
    if key=="uploads":params.append({"in":"query","name":"box_id","required":True,"schema":{"type":"string"}})
    if key=="diff":
        for n in ("from","to"):params.append({"in":"query","name":n,"required":n=="from","schema":{"type":"string"}})
    code="202" if async_run else "2XX"
    op=dict(operationId=verb+re.sub(r"[^A-Za-z0-9]+","_",path).rstrip("_"),parameters=params,responses={code:{"description":"Accepted" if async_run else "Successful response"},"default":{"description":"Request error","content":{"application/json":{"schema":{"$ref":"#/components/schemas/Error"}}}}})
    if public:op["security"]=[]
    if verb in ("post","put"):
        mime="multipart/form-data" if key=="uploads" else "application/json"
        schema={"type":"object","additionalProperties":True}
        if key in schemas:schema={"$ref":"#/components/schemas/"+key}
        if key=="uploads":schema={"type":"object","properties":{"file":{"type":"string","format":"binary"}}}
        op["requestBody"]={"content":{mime:{"schema":schema}}}
        if key=="imports":
            op["requestBody"]["content"]={k:{"schema":{"type":"string","format":"binary"}} for k in ["application/toml","application/zstd"]}
    paths.setdefault(path,{})[verb]=op
schemas={}
def schema(name,fields,required=()):
    schemas[name]={"type":"object","properties":{k:{"type":v} for k,v in fields.items()}}
    if required:schemas[name]["required"]=list(required)
schema("projects",dict(name="string",example="string"),["name"])
schema("state",dict(paused="boolean",version="integer"),["paused","version"])
schema("save-and-run",dict(expected_config_rev="integer",expected_head="string",expected_inputs="object",config="object"),["expected_config_rev","expected_head","expected_inputs","config"])
schema("submit",dict(decision="string",version="integer",values="object",comment="string"))
schema("actions",dict(action="string",expected_version="integer",version="integer"),["action","expected_version"])
schema("runs",dict(expected_config_rev="integer",form_payload="object"))
schema("views",dict(name="string",definition="object",id="string",expected_revision="integer"),["name","definition"])
schema("inspect",dict(at="string",definition="object",selection="object",offset="integer",limit="integer",box_id="string",edge_id="string",field="string"))
schema("query",dict(at="string",selection="object",offset="integer",limit="integer"))
schema("sessions",dict(username="string",password="string",bootstrap="string"))
schema("exceptions",dict(scheduled_at_ms="integer",schedule_version="integer"),["scheduled_at_ms","schedule_version"])
schema("messages",dict(message="string",model="string",selection="object",at="string"))
schema("Error",dict(error="string",message="string"))
for module in ("access","routes/v2","routes/views","routes/eval","routes/history","routes/decisions","routes/save_run","routes/prune","routes/assistant"):
    src=(server/(module+".rs")).read_text()
    for match in re.finditer(r'\.route\(\s*"([^"]+)"\s*,\s*([^)]+?\)(?:\s*\.\s*\w+\s*\([^)]+\))*)',src):
        path,routes=match.groups()
        for method in re.findall(r"\b(get|post|put|delete|patch)\s*\(",routes):
            add(path,method)
for k in ("graph","snapshot","checkout","brief","history","branches","commits","diff","revisions"):add("/projects/:project/"+k,"get")
for k in ("branches","commits","edits","merges","reverts"):add("/projects/:project/"+k,"post")
spec={"openapi":"3.1.0","info":{"title":"AUTO operator API","version":"2.5.0","description":"Route index and common request shapes. Tool parameters come from /apps. View definitions use /primitives."},"servers":[{"url":"/api/v2"}],"security":[{"token":[]},{"session":[]}],"components":{"securitySchemes":{"token":{"type":"http","scheme":"bearer"},"session":{"type":"apiKey","name":"auto_session","in":"cookie"}},"schemas":schemas},"paths":paths}
(root/"openapi.json").write_text(json.dumps(spec,indent=2,sort_keys=True)+"\n")
print(len(paths),"paths,",sum(map(len,paths.values())),"operations")

# An example request and answer for every method, made from the schema and checked against it.
import json
from pathlib import Path
from jsonschema import Draft202012Validator
ROOT=json.loads((Path(__file__).resolve().parents[2]/'schema/protocol.json').read_text()); D=ROOT['$defs']
def ref(s):
    while isinstance(s,dict) and '$ref' in s: s=D[s['$ref'].split('/')[-1]]
    return s
NAME={'page':'p1','url':'https://shop.example/coffees','title':'Coffees','key':'Enter','site':'shop.example','username':'alex','password':'…','session':'s1','name':'order-status','selector':'#add-to-cart','reason':'The page shows a security check.','label':'search','format':'pytest','field':'password','source':"result(args.url)",'text':'Kenya','role':'button','state':'s:43','action':'a7','agent':'my-bot','subscription':'e1','script':'r1','run':'b1','blob':'…','protocol':'0.1','engine':'webkit','version':'0.1.0','question':'Which article?','path':'/Users/you/report.pdf','method':'GET','host':'shop.example','markdown':'# Coffees\n\nEight coffees from farms we buy from …','cursor':42,'seq':42,'status':200,'settled_ms':340,'id':'x12','kind':'page.loaded','origin':'https://shop.example','size':18230,'bytes':18230,'ref':14,'step':3,'time':'2026-12-20T10:15:00Z','ts':1797761700000,'code':'def test_signup(purowser_session): …','data':'iVBORw0KGgo…','media_type':'image/png','width':1280,'height':800,'created':1797761700000}
YES={'trusted','enabled','visible','in_viewport','journaled','complete','ok','solved','accept','on','headless','trusted_input','granted','checked','decrypted'}
# Values that depend on what they are part of.
PART={'Node':{'name':'Add to cart','ops':['click']},'Capabilities':{'platform':'macos','engine_version':'21622.2.11','methods':['hello','page.open','act.click']},'Owner':None}
def val(s,name='',depth=0):
    if isinstance(s,bool): return {}
    kind=s.get('$ref','').split('/')[-1]; s=ref(s)
    if kind=='Owner': return {'agent':'my-bot'}
    if kind=='Decision': return {'type':'drop'}
    if 'const' in s: return s['const']
    if 'enum' in s: return NAME[name] if NAME.get(name) in s['enum'] else s['enum'][0]
    for k in ('oneOf','anyOf'):
        if k in s:
            opts=[o for o in s[k] if isinstance(ref(o),dict) and ref(o).get('type')!='null']; return val(opts[0],name,depth)
    if 'allOf' in s: return val(s['allOf'][0],name,depth)
    t=s.get('type'); t=[x for x in t if x!='null'][0] if isinstance(t,list) else t
    if t=='object' or 'properties' in s:
        got={k:val(s['properties'][k],k,depth+1) for k in s.get('required',[])} if depth<5 else {}
        if set(got)=={'name','value'}: got={'name':'accept','value':'application/json'}
        return {k:(PART.get(kind) or {}).get(k,v) for k,v in got.items()}
    if t=='array':
        n=s.get('minItems',1 if depth<3 else 0)
        if s.get('minItems')==2 and ref(s['items']).get('type')=='number': return [312,480]
        if s.get('minItems')==4: return [24,310,120,36]
        return [val(s['items'],name.rstrip('s'),depth+1) for _ in range(n)] if 'items' in s else []
    if t in('integer','number'):
        v=NAME.get(name); return v if isinstance(v,(int,float)) else 1
    if t=='boolean': return name in YES
    if t=='string': v=NAME.get(name); return v if isinstance(v,str) else (name or 'text').replace('_',' ')
    return {} if t is None else None
# What the bare minimum would leave unclear, by hand; the check below keeps these honest too.
MORE={'page.open':{'url':'https://shop.example/coffees'},'act.type':{'target':{'ref':3},'text':'Kenya','clear':True},'act.select':{'target':{'ref':9},'label':'Germany'},'act.fill':{'target':{'ref':3},'value':'Alex Doe'},'act.scroll':{'target':{'ref':31}},'act.drag':{'target':{'ref':14},'to':{'ref':22}},'tree.view':{'find':'add to cart'},'tree.read':{},'wait.text':{'text':'Added to cart'},'net.list':{'page':'p1'},'events.poll':{'since':41},'journal.query':{'since':0,'limit':20},'net.send':{'url':'https://shop.example/api/coffees?roast=light'},'act.click':{},'page.list':{},'workflow.run':{'name':'order-status','params':{'order':'BB-2712'}},'act.upload':{'target':{'ref':18},'files':['/Users/you/report.pdf']},'act.copy_image':{'target':{'ref':27}},'page.sleep_after':{'secs':1800},'resources.block':{'kinds':['image','font']},'page.dialog':{'accept':True},'act.fill_form':{'fields':[{'target':{'ref':4},'text':'Alex Doe'},{'target':{'ref':5},'label':'Germany'}]},'act.fill_credential':{'target':{'ref':6},'field':'password'}}
BACK={'act.copy_image':{'path':'/Users/you/kenya-nyeri.png','src':'https://shop.example/kenya-nyeri.png'},'net.fetch':{'body':'{"items": [{"name": "Kenya Nyeri", "price": 14}]}'}}
def pretty(v,ind=0,room=74):
    one=json.dumps(v,ensure_ascii=False)
    if len(one)+ind<=room or not isinstance(v,(dict,list)) or not v: return one
    p='  '
    if isinstance(v,dict): return '{\n'+',\n'.join(' '*(ind+2)+json.dumps(k)+': '+pretty(x,ind+2,room) for k,x in v.items())+'\n'+' '*ind+'}'
    return '[\n'+',\n'.join(' '*(ind+2)+pretty(x,ind+2,room) for x in v)+'\n'+' '*ind+']'
def request(q):
    # On as few lines as read well: the call, then what it is given.
    return '{"jsonrpc": "2.0", "id": 1, "method": "%s",\n "params": %s}'%(q['method'],pretty(q['params'],1,56))
def check(value,schema):
    return [e.message[:140] for e in Draft202012Validator({**schema,'$defs':D}).iter_errors(value)]
def both(m):
    d=ROOT['methods'][m]; ps=d.get('params') or {}; props=ref(ps).get('properties',{}) if ps else {}
    p=val(ps) if ps else {}; p=p if isinstance(p,dict) else {}
    for k,v in MORE.get(m,{}).items():
        if k in props: p[k]=v
    r=val(d['result']) if d.get('result') else {}
    for k,v in BACK.get(m,{}).items():
        if k in r: r[k]=v
    bad=check(p,ps)+check(r,d['result'] if d.get('result') else {})
    return {'jsonrpc':'2.0','id':1,'method':m,'params':p},{'jsonrpc':'2.0','id':1,'result':r},bad
if __name__=='__main__':
    n=0
    for m in ROOT['methods']:
        q,a,bad=both(m)
        if bad: n+=1; print('BAD',m,bad)
    print(len(ROOT['methods']),'methods,',n,'that do not pass the schema')
    for m in ('act.click','page.open','tree.view','act.type','net.send','events.poll','hello','workflow.run','journal.query'):
        q,a,_=both(m); print(m); print(pretty(q)); print(pretty(a)[:900])

import json,re,sys
from http.server import *
KEY='Bearer '+'k'*30
cat=json.load(open(sys.argv[1])); keep=sys.argv[3].split(',')
cat['items']=[i for i in cat['items'] if i['id'] in keep]
src={i['source'] for i in cat['items']}; cat['sources']={k:v for k,v in cat['sources'].items() if k in src}; cat['failed']=[]; cat['held']=[]
A={int(k.split(':')[0]):[v,int(k.split(':')[1])] for k,v in cat['sources'].items()}
class H(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(s,*a): print(s.command,s.path,flush=True)
    def out(s,c,o):
        b=o if isinstance(o,bytes) else json.dumps(o).encode(); s.send_response(c); s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p=s.path
        if p=='/catalog.json': return s.out(200,cat)
        if s.headers.get('Authorization')!=KEY: return s.out(401,{})
        if re.search(r'/releases\?',p): return s.out(200,[{'id':7,'tag_name':'conteudo','draft':False,'body':''},{'id':8,'tag_name':'catalogo','draft':False,'body':''}])
        if '/releases/7/assets' in p: return s.out(200,[{'id':i,'name':v[0],'size':v[1],'state':'uploaded'} for i,v in A.items()] if p.endswith('page=1') else [])
        if 'runs' in p: return s.out(200,{'workflow_runs':[{'id':1,'status':'completed'}]})
        s.out(404,{})
    def do_PATCH(s): s.out(200,{})
ThreadingHTTPServer(('127.0.0.1',int(sys.argv[2])),H).serve_forever()

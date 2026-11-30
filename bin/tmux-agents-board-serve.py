#!/usr/bin/env python3
"""Read-only loopback mission board; the CLI owns snapshot collection."""
import json
import re
import subprocess
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from socketserver import TCPServer
from urllib.parse import parse_qs, urlsplit

PAGE = r'''<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Mission board</title>
<style>
:root{color-scheme:light dark;font-family:system-ui,sans-serif;background:#101820;color:#edf3f6}
body{max-width:64rem;margin:auto;padding:1rem}h1{font-size:1.7rem;margin-bottom:.3rem}
header{position:sticky;top:0;background:#101820;padding:.5rem 0 1rem;border-bottom:1px solid #3e5263}
nav{display:flex;gap:.5rem;flex-wrap:wrap;margin:1rem 0}button{font:inherit;padding:.6rem .9rem;border:1px solid #617785;border-radius:.4rem;background:#20303e;color:inherit;cursor:pointer}
button[aria-pressed=true]{background:#bddcd6;color:#102725}label{display:block}#status,.meta{color:#b9c7d1;font-size:.9rem}
hr{border:0;border-top:1px solid #53616d;margin:2rem 0}section{margin:1.8rem 0}article{background:#1a2732;padding:1rem;margin:.7rem 0;border-left:3px solid #80c9bc;border-radius:.3rem;overflow-wrap:anywhere}
h2{font-size:1.2rem}h3{margin:0 0 .5rem;font-size:1rem}.done{border-color:#73808a;opacity:.8}
.agent-done{color:#b9c7d1}.agent-done>ul{color:#edf3f6}
.history{display:grid;gap:.8rem;padding:0;list-style:none}.history li{display:grid;grid-template-columns:5rem 6rem minmax(0,1fr);gap:.5rem;align-items:start}.history .entry-text{white-space:pre-wrap}.history .author{display:block;color:#b9c7d1;font-size:.8rem}@media(max-width:480px){.history li{grid-template-columns:5rem minmax(0,1fr)}.history .entry-text{grid-column:1/-1}}
summary{cursor:pointer;padding:.7rem 0}pre{white-space:pre-wrap;overflow-wrap:anywhere;font-size:.85rem}ul{padding-left:1.2rem}li{padding:.3rem 0;overflow-wrap:anywhere}
</style>
<header><h1>Mission board</h1><p id="status" role="status">Loading…</p>
<nav aria-label="Board view"><button data-view="current" aria-pressed="true">Current project</button><button data-view="running" aria-pressed="false">Running</button><button data-view="projects" aria-pressed="false">All projects</button></nav>
<label><input id="all" type="checkbox"> Show earlier completed missions</label>
<label><input id="done-agents" type="checkbox"> Show done agents</label></header>
<main id="board"></main>
<script>
let view='current', refreshing=false;
const opened=new Set(), board=document.querySelector('#board'), status=document.querySelector('#status');
// All external text enters the DOM through textContent, never HTML parsing.
function node(tag,text,cls){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;}
function agents(items){
 const ul=node('ul'), showDone=document.querySelector('#done-agents').checked;
 function visible(a){return showDone||a.status!=='done'||a.role==='main'||a.children.some(visible);}
 function append(items,target){
  let hidden=0;
  for(const a of items){
   if(!visible(a)&&!a.keep_done){hidden+=1+append(a.children,target);continue;}
   const li=node('li',`${a.name} · ${a.kind} · ${a.model} · ${a.status}${a.activity==='-'?'':' · '+a.activity}`,a.status==='done'?'agent-done':'');
   if(a.children.length)li.append(agents(a.children));target.append(li);
  }
  return hidden;
 }
 const hidden=append(items,ul);
 if(hidden)ul.append(node('li',`✓ ${hidden} done`,'meta'));
 return ul;
}
function relativeTime(epoch,now=Date.now()){
 const seconds=Math.max(0,Math.floor(now/1000-Number(epoch)));
 for(const [unit,size] of [['d',86400],['h',3600],['m',60],['s',1]])if(seconds>=size||size===1)return `${Math.floor(seconds/size)}${unit} ago`;
}
function timestamp(epoch){const e=node('time',relativeTime(epoch));const date=new Date(Number(epoch)*1000);e.dateTime=date.toISOString();e.title=date.toLocaleString();return e;}
function history(entries,owner){
 if(!entries.length)return node('p','No history yet.','meta');
 const list=node('ul',undefined,'history');
 for(const entry of entries){
  const row=node('li'), text=node('span',entry.text,'entry-text');
  if(entry.author!==owner)text.append(node('span',entry.short_author,'author'));
  row.append(timestamp(entry.time),node('span',(entry.kind==='done'?'✓ ':'')+entry.kind,'meta'),text);list.append(row);
 }
 return list;
}
function render(data){
 const content=document.createDocumentFragment();
 let first=true;
 for(const p of data.projects){
  if(!first)content.append(node('hr'));
  first=false;
  const section=node('section');section.append(node('h2',p.project));
  const recent=new Set(p.missions.filter(m=>m.status==='done').sort((a,b)=>(Number(b.done_time)||Number(b.updated))-(Number(a.done_time)||Number(a.updated))).slice(0,3).map(m=>m.id));
  let hidden=0;
  for(const m of p.missions){
   if(m.status==='done'&&!document.querySelector('#all').checked&&!recent.has(m.id)){hidden++;continue;}
   const article=node('article',undefined,m.status==='done'?'done':'');
   const meta=node('p',`${m.status} · ${m.owner} · updated `,'meta');meta.append(timestamp(m.updated));
   article.append(node('h3',`${m.id}  ${m.title}`),meta);
   if(m.done||m.latest)article.append(node('p',m.status==='done'?m.done:m.latest));
   if(m.entries.length){
   const key=JSON.stringify([p.project,m.id]), details=node('details');details.open=opened.has(key);
   details.append(node('summary',`History (${m.entries.length})`),history(m.entries,m.owner));
   details.addEventListener('toggle',()=>{if(details.isConnected){if(details.open)opened.add(key);else opened.delete(key);}});
   article.append(details);
   }else article.append(node('p','No history yet.','meta'));
   const attached=p.agents.filter(a=>a.board_mission===m.id);
   if(attached.length)article.append(agents(attached));
   if(m.status!=='done'&&!m.owner_live&&!m.tagged_live)article.append(node('p',`⚠ owner gone (${m.owner})`,'meta'));
   section.append(article);
  }
  if(hidden)section.append(node('p',`${hidden} earlier completed missions hidden`,'meta'));
  if(!p.missions.length)section.append(node('p','No missions in this view.','meta'));
  const unattached=p.agents.filter(a=>!a.board_mission);
  if(unattached.length){section.append(node('h3','Live agents'),agents(unattached));}
  content.append(section);
 }
 if(!data.projects.length)content.append(node('p',data.view==='running'?'Nothing running right now':'No project records yet.'));
 board.replaceChildren(content);
}
async function refresh(){
 if(refreshing)return;
 refreshing=true;const requestedView=view;
 try{const response=await fetch('/board.json?view='+requestedView,{cache:'no-store'});if(!response.ok)throw new Error('Board unavailable');const data=await response.json();if(requestedView!==view)return;render(data);status.textContent='Updated '+new Date().toLocaleTimeString()+' · refreshes every 3 seconds';}
 catch(error){if(requestedView===view)status.textContent='Refresh failed; retrying in 3 seconds.';}
 finally{refreshing=false;if(requestedView!==view)refresh();}
}
for(const button of document.querySelectorAll('[data-view]'))button.addEventListener('click',()=>{view=button.dataset.view;for(const b of document.querySelectorAll('[data-view]'))b.setAttribute('aria-pressed',String(b===button));refresh();});
document.querySelector('#all').addEventListener('change',refresh);
document.querySelector('#done-agents').addEventListener('change',refresh);
refresh();setInterval(refresh,3000);
</script></html>'''


def make_handler(board_command):
    class Handler(BaseHTTPRequestHandler):
        timeout = 10

        def parse_request(self):
            if not super().parse_request():
                return False
            hosts = self.headers.get_all('Host', [])
            host = hosts[0].lower() if len(hosts) == 1 else ''
            local = host in (f'127.0.0.1:{self.server.server_port}',
                             f'localhost:{self.server.server_port}')
            # Tailscale Serve preserves the incoming Host for HTTP backends.
            tailnet = re.fullmatch(r'(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+ts\.net(?::[0-9]{1,5})?', host)
            if not local and not tailnet:
                self.send_error(403, 'Host is not allowed')
                return False
            return True

        def respond(self, code, content, content_type):
            self.send_response(code)
            self.send_header('Content-Type', content_type)
            self.send_header('Content-Length', str(len(content)))
            self.send_header('Cache-Control', 'no-store')
            self.send_header('X-Content-Type-Options', 'nosniff')
            self.end_headers()
            self.wfile.write(content)

        def do_GET(self):
            url = urlsplit(self.path)
            if url.path == '/':
                self.respond(200, PAGE.encode(), 'text/html; charset=utf-8')
            elif url.path == '/board.json':
                view = parse_qs(url.query).get('view', ['current'])[0]
                if view not in ('current', 'running', 'projects'):
                    self.respond(400, b'{"error":"invalid view"}', 'application/json')
                    return
                args = [str(board_command), '--json']
                if view != 'current':
                    args.append('--' + view)
                try:
                    result = subprocess.run(args, capture_output=True, check=True, timeout=15)
                    json.loads(result.stdout)
                except (subprocess.SubprocessError, OSError, ValueError):
                    self.respond(503, b'{"error":"board snapshot unavailable"}', 'application/json')
                    return
                self.respond(200, result.stdout, 'application/json; charset=utf-8')
            else:
                self.respond(404, b'Not found\n', 'text/plain; charset=utf-8')

        def log_message(self, *_args):
            pass

    return Handler


class BoardHTTPServer(ThreadingHTTPServer):
    def server_bind(self):
        # The listener uses a numeric loopback address. HTTPServer's getfqdn
        # adds an unnecessary resolver dependency before announcing readiness.
        TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


def main():
    port = int(sys.argv[1])
    if not 0 <= port <= 65535:
        raise ValueError('port must be between 0 and 65535')
    command = Path(__file__).resolve().with_name('tmux-agents-board')
    if '--ensure' in sys.argv[2:]:
        # Another sequence may already own this board listener. An unrelated
        # listener must still report a bind failure instead of being accepted.
        from urllib.request import urlopen
        try:
            with urlopen(f'http://127.0.0.1:{port}/', timeout=2) as response:
                if response.read() == PAGE.encode():
                    return
        except OSError:
            pass
    with BoardHTTPServer(('127.0.0.1', port), make_handler(command)) as server:
        print(f'Mission board: http://127.0.0.1:{server.server_port}', flush=True)
        try:
            if '--session' in sys.argv[2:]:
                session = sys.argv[sys.argv.index('--session') + 1]
                server.timeout = 1
                while subprocess.run(['tmux', 'has-session', '-t', session],
                                     stdout=subprocess.DEVNULL,
                                     stderr=subprocess.DEVNULL).returncode == 0:
                    server.handle_request()
            else:
                server.serve_forever()
        except KeyboardInterrupt:
            pass


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(f'tmux-agents board: {error}')

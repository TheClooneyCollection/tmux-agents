#!/usr/bin/env bash
# Exercise the real page at phone width with synthetic board snapshots.
set -euo pipefail
cd "$(dirname "$0")/.."
. tests/helpers/environment.sh
python3 - <<'PY'
import html, os, select, shutil, subprocess, sys, tempfile
from pathlib import Path
chrome = shutil.which('google-chrome') or shutil.which('chromium') or '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
if not Path(chrome).is_file():
    print('SKIP: board phone test requires Chrome or Chromium')
    sys.exit()
from urllib.request import urlopen
# Fetch the page the board server really serves, so the Rust leg checks the
# Rust binary's page. Stubbed tmux and state keep it off the user's server.
cli = str(Path('bin/tmux-agents').resolve())
with tempfile.TemporaryDirectory() as tmp:
    stub = Path(tmp)/'bin'; stub.mkdir()
    (stub/'tmux').write_text('#!/bin/sh\nexit 1\n'); (stub/'tmux').chmod(0o755)
    env = dict(os.environ, PATH=str(stub)+os.pathsep+os.environ['PATH'], XDG_STATE_HOME=tmp+'/state')
    env.pop('TMUX', None); env.pop('TMUX_PANE', None)
    server = subprocess.Popen([cli,'board','--serve','0'],cwd=tmp,env=env,stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    try:
        assert select.select([server.stdout],[],[],10)[0], 'board server did not announce readiness'
        address = server.stdout.readline().strip()
        assert address.startswith('Mission board: http://127.0.0.1:'), (address, server.poll())
        with urlopen(address.split(' ',2)[2]+'/',timeout=10) as response:
            page = response.read().decode()
    finally:
        server.terminate()
        try: server.wait(timeout=5)
        except subprocess.TimeoutExpired: server.kill(); server.wait()
checks = """
const agent=(name,status,children=[])=>({name,status,children,kind:'stub',model:'test',activity:'-',board_mission:''});
const solo={project:'Alpha',missions:[],agents:[{...agent('alpha-main','needs you'),role:'main'},
 agent('ad-hoc','idle',[agent('helper','working'),agent('review','permission'),agent('mail','message waiting')])]};
const quiet={project:'Beta',missions:[],agents:[agent('quiet','idle')]};
const author={...agent('gamma-main','needs you'),role:'main'};
const mixed={project:'Gamma',missions:[{id:'M1',title:'Build',status:'active',updated:1,crew:[author]}],agents:[author,agent('free','working')]};
const errors=[];
for(view of ['running','project','all'])for(mode of ['lanes','list','timeline']){
 render({view,projects:view==='project'?[solo]:[solo,quiet,mixed]});
 const text=board.innerText;
 function check(ok,label){if(!ok)errors.push(view+' '+mode+' '+label);}
 check(innerWidth===390&&document.documentElement.scrollWidth<=390,'width '+document.documentElement.scrollWidth);
 const summary=board.querySelector('.needs-block')?.innerText||'';
 check(summary.includes(view==='project'?'Needs you · 2':'Needs you · 3'),'attention count');
 check(summary.includes('Alpha / alpha-main')&&summary.includes('Alpha / review'),'permission and needs you');
 check(!summary.includes('Gamma / gamma-main')&&!board.querySelector('div.ask-button'),'no duplicate or fake button');
 if(view!=='project')check(summary.includes('Gamma / M1'),'mission covers main');
 const section=board.querySelector('.project-head').parentElement;
 check(section.innerText.includes('Live agents')&&section.querySelector('.agent-tree')?.innerText.includes('alpha-main'),'live agents');
 if(mode==='lanes'){
  const lane=section.querySelector('.lane-needs')?.innerText||'';
  check(lane.includes('Needs you · 2')&&lane.includes('Alpha / alpha-main')&&lane.includes('Alpha / review'),'unassigned requests');
 }else check(!section.querySelector('.lanes,.timeline,.empty'),'empty layout');
 for(const value of ['alpha-main','needs you','helper','working','permission','message waiting'])check(text.includes(value),value);
 check(text.includes('ad-hoc')===(view!=='running'),'idle parent');
 check(text.includes('Beta')===(view==='all'),'idle project');
 if(view!=='project')check(text.includes('Gamma')&&text.includes('Build')&&text.includes('free'),'later project');
}
parent.postMessage(errors.join(', ')||'passed','*');
"""
page = page.replace('avatarLegend();readURL();refresh();setInterval(refresh,3000);',checks)
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp)/'frame.html'
    path.write_text('<body><script>window.addEventListener("message",e=>document.body.dataset.result=e.data)</script><iframe width="390" height="844" srcdoc="'+html.escape(page)+'"></iframe>')
    result = subprocess.run([chrome,'--headless=new','--disable-gpu','--disable-background-networking',
        '--user-data-dir='+tmp+'/profile','--virtual-time-budget=1000','--dump-dom',path.as_uri()],capture_output=True,text=True,timeout=30,check=True)
    assert 'data-result="passed"' in result.stdout, (result.stdout[:500],result.stderr[-500:])
PY

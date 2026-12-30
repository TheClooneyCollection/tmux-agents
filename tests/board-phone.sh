#!/usr/bin/env bash
# Exercise the real page at phone width with synthetic board snapshots.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 - <<'PY'
import html, runpy, shutil, subprocess, sys, tempfile
from pathlib import Path
chrome = shutil.which('google-chrome') or shutil.which('chromium') or '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'
if not Path(chrome).is_file():
    print('SKIP: board phone test requires Chrome or Chromium')
    sys.exit()
sys.path.insert(0, 'bin')
import os
# The Rust leg checks the page the Rust binary embeds, not the Python copy.
if os.environ.get('TMUX_AGENTS_IMPL') == 'rust':
    page = Path('rust/crates/cli/assets/board.html').read_text()
else:
    page = runpy.run_path('bin/tmux-agents-board-serve.py')['PAGE']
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

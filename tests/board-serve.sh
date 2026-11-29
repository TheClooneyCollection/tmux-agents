#!/usr/bin/env bash
# Loopback HTTP lifecycle, read-only routes, full JSON history and snapshot failure.
set -euo pipefail
here="$(cd "${BASH_SOURCE[0]%/*}/.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/tmux-agents-board-serve.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/project" "$tmp/state/tmux-agents/missions/project"
cat > "$tmp/bin/tmux" <<'STUB'
#!/usr/bin/env bash
case "$1" in
  show-option) printf 'agents\n' ;;
  show-options) exit 0 ;;
  list-panes) [ ! -f "$SERVE_FAIL" ] ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$tmp/bin/tmux"
export PATH="$tmp/bin:$PATH" XDG_STATE_HOME="$tmp/state" SERVE_FAIL="$tmp/fail"
cd "$tmp/project"
python3 - "$here/bin/tmux-agents" "$tmp" <<'PY'
import json
import os
import select
import subprocess
import sys
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

cli, tmp=sys.argv[1],Path(sys.argv[2])
missions=tmp/'state/tmux-agents/missions/project'
malicious='<script>alert("mission")</script> 汉字 & history'
(missions/'M1.mission').write_text(f'id=M1\ntitle={malicious}\nowner=absent\nstatus=active\ncreated=1\nupdated=2\n')
(missions/'M1.log').write_text(f'1\tauthor\tprogress\t{malicious}\n2\tauthor\tdone\tFull history\n')
(missions/'M2.mission').write_text('id=M2\ntitle=Done\nowner=absent\nstatus=done\ncreated=1\nupdated=2\n')
other=missions.parent/'other';other.mkdir()
(other/'M1.mission').write_text('id=M1\ntitle=Other\nowner=absent\nstatus=active\ncreated=1\nupdated=2\n')
process=subprocess.Popen([cli,'board','--serve','0'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
try:
 assert select.select([process.stdout],[],[],10)[0], 'server did not announce readiness'
 address=process.stdout.readline().strip()
 assert address.startswith('Mission board: http://127.0.0.1:'), (address,process.poll())
 base=address.split(' ',2)[2]
 def fetch(path):
  with urlopen(base+path,timeout=10) as response:
   return response.read(),response.headers
 page,headers=fetch('/')
 assert headers['Content-Type']=='text/html; charset=utf-8'
 assert b'name="viewport"' in page and b'3000' in page
 assert b"node('details')" in page and b'textContent=text' in page
 assert b'innerHTML' not in page and malicious.encode() not in page
 assert all(f'data-view="{v}"'.encode() in page for v in ('current','running','projects'))
 current=json.loads(fetch('/board.json')[0])
 assert current['projects'][0]['project']=='project',current
 mission=next(m for m in current['projects'][0]['missions'] if m['id']=='M1')
 assert mission['title']==malicious and len(mission['log'])==2, mission
 running=json.loads(fetch('/board.json?view=running')[0])
 assert len(running['projects'])==2 and all(m['status']!='done' for p in running['projects'] for m in p['missions']),running
 assert len(json.loads(fetch('/board.json?view=projects')[0])['projects'])==2
 for path,method,code in [('/missing','GET',404),('/board.json?view=invalid','GET',400),('/board.json','POST',501),('/','DELETE',501)]:
  try: urlopen(Request(base+path,method=method),timeout=10)
  except HTTPError as error: assert error.code==code,(path,error)
  else: raise AssertionError((method,path,'was accepted'))
 Path(os.environ['SERVE_FAIL']).touch()
 try: fetch('/board.json')
 except HTTPError as error: assert error.code==503,error
 else: raise AssertionError('snapshot failure returned success')
 Path(os.environ['SERVE_FAIL']).unlink()
 assert json.loads(fetch('/board.json')[0])['view']=='current'
finally:
 process.terminate()
 process.communicate(timeout=5)
for args in [('--serve','invalid'),('--serve','65536'),('--serve','-1'),('--serve','--watch'),('--serve','--json'),('--json','--watch')]:
 assert subprocess.run([cli,'board',*args],capture_output=True,timeout=5).returncode!=0,args
print('PASS: board serve loopback, page, JSON views, history, read-only routes, errors and shutdown')
PY

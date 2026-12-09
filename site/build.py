#!/usr/bin/env python3
"""Build the bilingual static landing page and sample-data board, offline."""
import json
import re
import shutil
import subprocess
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SITE = Path(__file__).resolve().parent
BASE = "https://tmux-agents.clooney.io/"

TERM_CSS = r"""
.term{--t-bg:#2b303b;--t-bg2:#323846;--t-ink:#dde3ec;--t-dim:#8e97a8;--t-faint:#5d6576;
 --t-yel:#f0c674;--t-grn:#a8cc8c;--t-blu:#8fbcdb;--t-pnk:#e0a0b0;--t-line:#454c5c;
 background:var(--t-bg);color:var(--t-ink);border-radius:12px;overflow:hidden;
 font:12.5px/1.6 ui-monospace,"SF Mono",Menlo,Consolas,monospace;
 box-shadow:0 30px 80px -30px rgba(0,0,0,.55),0 0 0 1px rgba(255,255,255,.06);position:relative;text-align:left}
.term *{box-sizing:border-box}
.term .bar{display:flex;align-items:center;gap:7px;padding:9px 12px;background:#262a33;color:var(--t-dim);font:600 12px system-ui,sans-serif}
.term .bar i{width:11px;height:11px;border-radius:50%;display:inline-block}
.term .bar i:nth-child(1){background:#ff5f57}.term .bar i:nth-child(2){background:#febc2e}.term .bar i:nth-child(3){background:#28c840}
.term .bar span{margin-left:8px}
.term .panes{display:grid;grid-template-columns:1.05fr 1fr;grid-template-rows:auto 1fr;min-height:420px}
.term .pane{padding:10px 14px;min-width:0;overflow:hidden;transition:opacity .25s,filter .25s}
.term .pane.chat{grid-row:1/3;border-right:1px solid var(--t-line)}
.term .pane.board{border-bottom:1px solid var(--t-line)}
.term .l{white-space:pre;overflow:hidden;text-overflow:ellipsis}
.term .w{white-space:normal}
.term .dim{color:var(--t-dim)}.term .faint{color:var(--t-faint)}.term .yel{color:var(--t-yel)}
.term .grn{color:var(--t-grn)}.term .blu{color:var(--t-blu)}.term .pnk{color:var(--t-pnk)}
.term .b{font-weight:700}
.term .hl{background:var(--t-yel);color:#1d1f24;padding:0 3px}
.term .you{background:#444b5b;padding:2px 6px;margin:6px -14px;padding-left:14px}
.term .gap{height:.8em}
.term .status{display:flex;justify-content:center;gap:14px;flex-wrap:wrap;padding:5px 10px;background:#262a33;font-size:11.5px;color:var(--t-dim)}
.term .status .needs{background:var(--t-yel);color:#1d1f24;padding:0 6px;font-weight:700}
.term .sel{color:var(--t-blu)}
/* popups */
.term .pop{position:absolute;inset:44px 4% 34px;background:var(--t-bg);border:1px solid #9aa3b5;display:none;
 box-shadow:0 0 0 9999px rgba(20,22,28,.55)}
.term .pop .ttl{position:absolute;top:-.8em;left:14px;background:var(--t-bg);padding:0 6px;color:var(--t-ink)}
.term .pop.list{grid-template-columns:44% 1fr;gap:10px;padding:14px 10px 10px}
.term .pop .rows .cur{background:#3b4252}
.term .pop .rows .cur:before{content:"";display:inline-block;width:3px;height:1em;background:var(--t-pnk);margin-right:6px;vertical-align:-2px}
.term .pop .prev{border:1px solid var(--t-line);padding:8px 10px;overflow:hidden}
.term .pop .keys{border:1px solid var(--t-line);padding:4px 8px;margin-top:10px;color:var(--t-dim)}
.term .pop.open{padding:16px 14px 10px}
.term[data-view="board"] .pane.chat,.term[data-view="board"] .pane.shell{opacity:.35;filter:saturate(.4)}
.term[data-view="chat"] .pane.board,.term[data-view="chat"] .pane.shell{opacity:.35;filter:saturate(.4)}
.term[data-view="list"] .pop.list{display:grid}
.term[data-view="open"] .pop.open{display:block}
@media (max-width:640px){
 .term{font-size:10.5px;line-height:1.55}
 .term .panes{grid-template-columns:1fr;grid-template-rows:auto}
 .term .pane.chat{grid-row:auto;border-right:0;border-bottom:1px solid var(--t-line)}
 .term .pane.shell{display:none}
 .term .pop{inset:40px 2% 30px}
 .term .pop.list{grid-template-columns:1fr;grid-template-rows:auto 1fr}
 .term .hide-sm{display:none}
}
"""

def chat_pane():
    return """<div class="pane chat">
<div class="l"><span class="pnk b">▞▚</span> <span class="b">Claude Code</span> <span class="dim">· Opus 5.5</span></div>
<div class="l you">❯ Keep the four missions moving. What needs me?</div>
<div class="gap"></div>
<div class="w">● Four missions are running under their own interfaces. I coordinate each one.</div>
<div class="gap"></div>
<div class="l">  <span class="b">M4</span>  README refresh</div>
<div class="w dim" style="padding-left:2ch">Two layouts are ready. The team needs your pick of the opening screenshot.</div>
<div class="gap"></div>
<div class="l">  <span class="b">M3</span>  Multi-line briefs <span class="dim">· integrating</span></div>
<div class="l">  <span class="b">M2</span>  Stable release branch <span class="dim">· checks running</span></div>
<div class="l">  <span class="b">M1</span>  Board helper counts <span class="grn">· ready to push</span></div>
<div class="gap"></div>
<div class="l you">❯ Can M2 and M3 keep going while I choose?</div>
<div class="gap"></div>
<div class="w">● Yes. Only M4 waits on you. I'll bring back decisions and finished work here.</div>
<div class="gap"></div>
<div class="l dim">✻ Coordinating four missions</div>
</div>"""

def board_pane():
    return """<div class="pane board">
<div class="l b">Mission board · tmux-agents</div>
<div class="gap"></div>
<div class="l"><span class="yel">▸ pinned</span></div>
<div class="l"> ○ main  <span class="dim">claude · opus</span>  <span class="dim">coordinating</span></div>
<div class="gap"></div>
<div class="l"><span class="sel">&gt;</span> M1 Board helper counts <span class="grn">ready-to-push</span> <span class="faint">4m</span></div>
<div class="l">   ○ m1-worker <span class="dim">codex · idle</span></div>
<div class="l">  M4 README refresh <span class="hl">needs-decision</span></div>
<div class="l"><span class="yel">◆</span>  m4-interface <span class="hl">needs you</span> <span class="dim">pick a layout</span></div>
<div class="l">  M3 Multi-line briefs <span class="blu">active</span> <span class="faint">2m</span></div>
<div class="l">   <span class="blu">⠿</span> m3-worker <span class="dim">codex · quoting tests</span></div>
<div class="l">  M2 Stable release branch <span class="blu">active</span></div>
<div class="l">   <span class="blu">⠿</span> m2-worker <span class="dim">codex · upgrade paths</span></div>
</div>"""

def shell_pane():
    return """<div class="pane shell">
<div class="l"><span class="grn">demo</span>@studio <span class="blu">~/tmux-agents</span> (dev|✓)</div>
<div class="l">$ tmux-agents board --watch</div>
<div class="l"><span class="grn">demo</span>@studio <span class="blu">~/tmux-agents</span> (dev|✓)</div>
<div class="l">$ <span style="background:#e7c7cf">&nbsp;</span></div>
</div>"""

def status_bar():
    return """<div class="status"><span class="needs">◆ m4-interface: NEEDS YOU</span><span>tmux-agents <span class="yel">◆ 1</span> <span class="blu">⠿ 2</span> ○ 3</span><span class="hide-sm">0 home  1 blog  <b style="color:#dde3ec">2 tmux-agents*</b></span></div>"""

TERM = TERM_CSS.split("@media (max-width:640px)")[0] + r"""
.tw{container-type:inline-size}
@container (max-width:620px){
 .term{font-size:10.5px;line-height:1.55}
 .term .pane{padding:8px 10px}
 .term .you{margin:5px -10px;padding-left:10px}
 .term .pane.shell{display:none}
 .term .panes{grid-template-rows:auto;min-height:330px}
 .term .pane.chat{grid-row:auto}
 .term .hide-sm{display:none}
 .term .pop{inset:36px 2% 28px}
}
@container (max-width:440px){
 .term .panes{grid-template-columns:1fr}
 .term .pane.chat{border-right:0;border-bottom:1px solid var(--t-line)}
 .term .pop.list{grid-template-columns:1fr;grid-template-rows:auto 1fr}
}
"""

INSTALL = "Install tmux-agents for me by following https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md"

M = 60  # times below are seconds before "now"; the stub turns them into epoch seconds


def crew(name, role, kind, status, first, last, activity, entries=3):
    return dict(name=name, short=role, role=role, kind=kind, status=status, first=-first, last=-last,
                activity=activity, entries=entries)


def e(author, role, kind, ago, text):
    return dict(author=author, short_author=role, kind=kind, time=-ago, text=text)


MAIN = "claude-tmux-agents-main"
MISSIONS = [
    dict(id="M4", title="README refresh", status="design", needs_you=True, owner="claude-tmux-agents-m4-interface",
         goal="Refresh the README opening so a new visitor sees the team idea in one screen.",
         ask="Which opening screenshot should we use: A (chat left, board right) or B (board on top, chat below)?",
         latest="Two layouts ready; waiting for your pick.", created=-48 * M, updated=-60,
         branch="feat/readme-opening",
         crew=[crew("claude-tmux-agents-m4-interface", "interface", "claude", "needs you", 46 * M, 1 * M, "Asked: which opening screenshot?", 6),
               crew("codex-tmux-agents-m4-worker", "worker", "codex", "idle", 40 * M, 9 * M, "Rendered layouts A and B at 1440 and 390", 4)],
         entries=[e(MAIN, "main", "request", 47 * M, "Refresh the README opening; offer two layouts."),
                  e("claude-tmux-agents-m4-interface", "interface", "spawn", 40 * M, "Spawned worker for the screenshots."),
                  e("codex-tmux-agents-m4-worker", "worker", "progress", 26 * M, "Layout A rendered at 1440 and 390."),
                  e("codex-tmux-agents-m4-worker", "worker", "report", 9 * M, "Layouts A and B ready for review."),
                  e("claude-tmux-agents-m4-interface", "interface", "decision", 6 * M, "Keep the phone shot below the opening."),
                  e("claude-tmux-agents-m4-interface", "interface", "decision-request", 1 * M, "Which opening screenshot should we use?")],
         docs=[dict(path="docs/plans/readme-opening.md", root="repo", source="plan")],
         commits=[dict(sha="4e1c9a2", subject="docs(readme): draft opening layouts", time=-12 * M)]),
    dict(id="M3", title="Multi-line mission briefs", status="active", needs_you=False, owner="claude-tmux-agents-m3-interface",
         goal="Accept quoted multi-line text in mission briefs without breaking the log format.",
         latest="Parser change integrated; worker is checking quoted input.", created=-55 * M, updated=-2 * M,
         branch="feat/multiline-briefs",
         crew=[crew("claude-tmux-agents-m3-interface", "interface", "claude", "working", 54 * M, 2 * M, "Integrating the parser change", 7),
               crew("codex-tmux-agents-m3-worker", "worker", "codex", "working", 44 * M, 0, "Checking quoted multi-line input", 5),
               crew("claude-tmux-agents-m3-reviewer", "reviewer", "claude", "done", 30 * M, 21 * M, "Review: one edge case on CRLF", 2)],
         entries=[e(MAIN, "main", "request", 55 * M, "Support multi-line briefs."),
                  e("claude-tmux-agents-m3-interface", "interface", "spawn", 44 * M, "Spawned worker."),
                  e("codex-tmux-agents-m3-worker", "worker", "progress", 35 * M, "Parser accepts quoted blocks."),
                  e("claude-tmux-agents-m3-reviewer", "reviewer", "report", 21 * M, "One edge case on CRLF line endings."),
                  e("claude-tmux-agents-m3-interface", "interface", "decision", 18 * M, "Normalise CRLF before parsing."),
                  e("codex-tmux-agents-m3-worker", "worker", "progress", 4 * M, "tests/mission.sh: 41 passed.")],
         commits=[dict(sha="9b07d3e", subject="feat(mission): accept quoted multi-line briefs", time=-16 * M)]),
    dict(id="M2", title="Stable release branch", status="active", needs_you=False, owner="claude-tmux-agents-m2-interface",
         goal="Keep main on release tags and land daily work on dev.",
         latest="Checking upgrade paths; runner is watching CI.", created=-58 * M, updated=-3 * M, branch="dev",
         crew=[crew("claude-tmux-agents-m2-interface", "interface", "claude", "idle", 57 * M, 12 * M, "Waiting on the CI run", 4),
               crew("codex-tmux-agents-m2-worker", "worker", "codex", "working", 50 * M, 0, "Checking upgrade paths", 4),
               crew("claude-tmux-agents-m2-runner", "runner", "claude", "working", 14 * M, 0, "Watching CI on dev", 3)],
         entries=[e(MAIN, "main", "request", 58 * M, "Move daily landings to dev."),
                  e("codex-tmux-agents-m2-worker", "worker", "progress", 38 * M, "Upgrade path v2.8 to v2.9: ok."),
                  e("claude-tmux-agents-m2-interface", "interface", "spawn", 14 * M, "Spawned runner to watch CI."),
                  e("claude-tmux-agents-m2-runner", "runner", "report", 3 * M, "macOS job passed; Ubuntu running.")]),
    dict(id="M1", title="Board helper counts", status="ready-to-push", needs_you=False, owner="claude-tmux-agents-m1-interface",
         goal="Show how many helpers each mission uses on the board.",
         latest="Review passed; ready to push.", created=-59 * M, updated=-4 * M, branch="feat/helper-counts",
         crew=[crew("claude-tmux-agents-m1-interface", "interface", "claude", "idle", 59 * M, 4 * M, "Review passed; ready to push", 5),
               crew("codex-tmux-agents-m1-worker", "worker", "codex", "done", 52 * M, 25 * M, "Helper count checks passed", 3),
               crew("claude-tmux-agents-m1-reviewer", "reviewer", "claude", "done", 22 * M, 6 * M, "Approved", 2)],
         entries=[e(MAIN, "main", "request", 59 * M, "Show helper counts on the board."),
                  e("codex-tmux-agents-m1-worker", "worker", "report", 25 * M, "Counts render in list and lanes."),
                  e("claude-tmux-agents-m1-reviewer", "reviewer", "report", 6 * M, "Approved."),
                  e("claude-tmux-agents-m1-interface", "interface", "status", 4 * M, "Ready to push.")],
         commits=[dict(sha="c41f0b8", subject="feat(board): show helper counts", time=-20 * M)]),
    dict(id="M0", title="Faster agent list", status="done", needs_you=False, owner="claude-tmux-agents-m0-interface",
         goal="Open prefix + a in under 100 ms.", done="Landed on dev; list opens in about 60 ms.", latest="",
         created=-58 * M, updated=-30 * M, done_time=-30 * M, branch="dev",
         crew=[crew("claude-tmux-agents-m0-interface", "interface", "claude", "done", 58 * M, 30 * M, "Landed on dev", 3)],
         entries=[e(MAIN, "main", "request", 58 * M, "Make the agent list faster."),
                  e("claude-tmux-agents-m0-interface", "interface", "done", 30 * M, "Landed; list opens in about 60 ms.")]),
]
for m in MISSIONS:
    m.setdefault("docs", []); m.setdefault("commits", []); m.setdefault("ask", ""); m.setdefault("done", "")
    m.setdefault("done_time", 0); m.setdefault("log", []); m.update(helpers=len(m["crew"]), helper_limit=4, owner_live=True, tagged_live=True)
    m["worktree"] = ".worktrees/" + m["id"].lower()



def mini(pid, title, status, ago, latest, people, needs=False, ask=""):
    """A compact made-up mission for the other sample projects."""
    proj = PROJ
    cr = [crew(f"{k}-{proj}-{r}-{pid.lower()}", r, k, st, f0 * M, l0 * M, act, 2) for r, k, st, f0, l0, act in people]
    ent = [e(c["name"], c["role"], kind, abs(c["last"]) + 60, c["activity"])
           for c, kind in zip(cr, ["report", "progress", "decision", "report"])]
    ent.insert(0, e(f"claude-{proj}-main", "main", "request", ago * M, title + "."))
    m = dict(id=pid, title=title, status=status, needs_you=needs, ask=ask, owner=cr[0]["name"], goal=title + ".",
             latest=latest if status != "done" else "", done=latest if status == "done" else "",
             created=-ago * M, updated=-(min(abs(c["last"]) for c in cr) + 60), branch="main", crew=cr, entries=ent)
    if status == "done":
        m["done_time"] = m["updated"]
    return m


OTHER = []
PROJ = "pocket-weather"
OTHER.append(dict(project=PROJ, repo="~/Source/pocket-weather", missions=[
    mini("M7", "Rain alerts", "design", 50, "Two alert styles drafted.", [
        ("interface", "claude", "needs you", 48, 2, "Asked: short alert or detailed rain window?"),
        ("designer", "claude", "idle", 40, 12, "Drafted both alert styles")], needs=True,
         ask="Short alert or a detailed rain window?"),
    mini("M6", "Hourly forecast", "active", 56, "Forecast parser ready; cards in progress.", [
        ("interface", "claude", "working", 55, 1, "Wiring forecast cards"),
        ("worker", "codex", "working", 45, 0, "Building hourly cards"),
        ("researcher", "claude", "done", 52, 33, "Compared three forecast APIs")]),
    mini("M5", "Widget refresh", "ready-to-push", 59, "Review passed; ready to push.", [
        ("interface", "claude", "idle", 58, 7, "Ready to push"),
        ("reviewer", "codex", "done", 25, 9, "Approved")]),
]))
PROJ = "blog"
OTHER.append(dict(project=PROJ, repo="~/Source/blog", missions=[
    mini("M2", "Release timeline post", "active", 30, "Drafting the v2.9 entry.", [
        ("interface", "claude", "working", 29, 0, "Drafting the v2.9 entry")]),
    mini("M1", "Dark mode images", "done", 59, "Shipped; all covers have dark variants.", [
        ("interface", "claude", "done", 58, 20, "Shipped dark covers")]),
]))
PROJ = "dotfiles"
OTHER.append(dict(project=PROJ, repo="~/dotfiles", missions=[
    mini("M3", "Skill sync", "done", 57, "Skills updated to latest main.", [
        ("interface", "claude", "done", 56, 40, "Updated vendored skills")]),
]))

DATA = dict(view="project", start_project="tmux-agents", known=True, projects_without_missions=0,
            projects=[dict(project="tmux-agents", repo="~/Source/tmux-agents", missions=MISSIONS,
                           agents=[dict(name=MAIN, role="main", kind="claude", model="opus", status="idle", project="tmux-agents",
                                        pane="%1", parent="", mission="", board_mission="", activity="Waiting for replies",
                                        keep_done=False, children=[])])] + OTHER)
for p in DATA["projects"]:
    p.setdefault("agents", [])
    for m in p["missions"]:
        m.setdefault("docs", []); m.setdefault("commits", []); m.setdefault("done_time", 0); m.setdefault("log", [])
        m.setdefault("worktree", ".worktrees/" + m["id"].lower())
        m.update(helpers=len(m["crew"]), helper_limit=4, owner_live=True, tagged_live=True)
DATA["project_index"] = [dict(project=p["project"], active=sum(m["status"] != "done" for m in p["missions"]),
                              needs_you=sum(bool(m["needs_you"]) for m in p["missions"])) for p in DATA["projects"]]

STUB = """<script>
(()=>{const D=%s,T=new Set(['time','first','last','created','updated','done_time']);
function stamp(x){if(Array.isArray(x))return x.map(stamp);if(x&&typeof x==='object'){const o={};const now=Math.floor(Date.now()/1000);
 for(const k in x)o[k]=T.has(k)&&typeof x[k]==='number'?(x[k]===0&&k==='done_time'?0:now+x[k]):stamp(x[k]);return o}return x}
function scoped(u){const q=new URL(u,location.href).searchParams,v=q.get('view')||'current',d=JSON.parse(JSON.stringify(D));
 if(v==='current'){d.view='current';d.projects=d.projects.filter(p=>p.project===d.start_project)}
 else if(v==='project'){d.view='project';d.projects=d.projects.filter(p=>p.project===q.get('project'));d.known=d.projects.length>0}
 else if(v==='running'){d.view='running';d.projects=d.projects.map(p=>({...p,missions:p.missions.filter(m=>m.status!=='done')})).filter(p=>p.missions.length)}
 else d.view='projects';return d}
const f=window.fetch;window.fetch=(u,o)=>String(u).startsWith('/board.json')?Promise.resolve(new Response(JSON.stringify(stamp(scoped(u))),{headers:{'Content-Type':'application/json'}})):f(u,o);
history.pushState=history.replaceState.bind(history);
document.addEventListener('click',e=>{const a=e.target.closest('a[href^="/doc"]');if(a){e.preventDefault()}},true);
addEventListener('message',e=>{if(e.origin!==location.origin)return;const d=e.data||{};
 if(d.theme){const s=document.querySelector('#theme');if(s){s.value=d.theme;s.dispatchEvent(new Event('change'))}}
 if(d.mode){if(typeof closeDossier==='function')closeDossier();setMode(d.mode)}
 if(d.open){const b=[...document.querySelectorAll('.mission-title')].find(x=>x.closest('.mission')?.textContent.includes(d.open));if(b)b.click()}});
})();
</script>"""

EXTRA_CSS = "<style>body{overflow-x:hidden}</style>"


def board_page():
    src = (REPO / "bin" / "tmux-agents-board-serve.py").read_text()
    page = re.search(r"PAGE = r'''(.*?)'''", src, re.S).group(1)
    stub = STUB % json.dumps(DATA, separators=(",", ":"))
    i = page.index("<script")
    return page[:i] + EXTRA_CSS + stub + page[i:]


def release_version():
    try:
        return subprocess.check_output(
            ["git", "describe", "--tags", "--abbrev=0"],
            cwd=REPO, text=True, stderr=subprocess.DEVNULL,
        ).strip()
    except (OSError, subprocess.CalledProcessError):
        return "v2.9.0"


VERSION = release_version()
GH = "https://github.com/TheClooneyCollection/tmux-agents"
INSTALL_EN = INSTALL
INSTALL_ZH = "请按照 https://github.com/TheClooneyCollection/tmux-agents/blob/main/skills/tmux-agents-setup/SKILL.md 帮我安装 tmux-agents"

# ---------------------------------------------------------------- agents (popup data)
AGENTS = [
    dict(name="m4-interface", st='<span class="yel">◆ needs you</span>', parent="main", kind="Claude",
         prev=['• Two README openings are ready:', '  A. chat left, board right', '  B. board on top, chat below', '',
               '<span class="yel">? Which opening screenshot should we use?</span>'],
         open=['<span class="dim">[request from main via tmux-ask]</span>',
               'Refresh the README opening. Offer two layouts and ask the user to pick.', '',
               '• Layout A and B rendered at 1440 and 390.',
               '<span class="yel">? Which opening screenshot should we use?</span>', '',
               '<span class="youl">❯ <span class="type" data-text="A, and keep the phone shot below it.">A, and keep the phone shot below it.</span></span>', '',
               '<span class="after">● Got it. Finishing the README with layout A; I\'ll report back to main.</span>']),
    dict(name="m3-worker", st='<span class="blu"><span class="spin">⠿</span> working</span>', parent="m3-interface", kind="Codex",
         prev=['• Ran tests/mission.sh', '  └ 41 passed', '• Checking quoted multi-line input',
               '  <span class="dim"><span class="spin">⠿</span> Working (38s · esc to interrupt)</span>']),
    dict(name="m2-worker", st='<span class="blu"><span class="spin">⠿</span> working</span>', parent="m2-interface", kind="Codex",
         prev=['• Read docs/guides/install.md', '• Upgrade path v2.8 to v2.9: ok', '• Checking a fresh install on dev',
               '  <span class="dim"><span class="spin">⠿</span> Working (1m 12s)</span>']),
    dict(name="m1-worker", st='<span class="grn">✓ done</span>', parent="m1-interface", kind="Codex",
         prev=['• Helper count checks passed', '• Reported back to m1-interface', '<span class="grn">✓ done</span>']),
]


def lines(ls):
    return "".join(f'<div class="w">{l or "&nbsp;"}</div>' for l in ls)


def popup_list(cls="pop list"):
    rows = "".join(
        f'<div class="l row{" cur" if i == 0 else ""}" data-i="{i}">{a["name"]:<14} {a["st"]}</div>' for i, a in enumerate(AGENTS))
    pvs = "".join(
        f'<div class="pv{" on" if i == 0 else ""}" data-i="{i}"><div class="w dim">live preview · {a["name"]}</div><div class="gap"></div>{lines(a["prev"])}<div class="gap"></div><div class="w dim">› Ask {a["kind"]} to do anything</div></div>'
        for i, a in enumerate(AGENTS))
    return f"""<div class="{cls}"><span class="ttl">agents</span>
<div class="lst"><div class="l blu">agents&gt; <span class="cursor">&nbsp;</span></div>
<div class="l dim">  NAME           STATUS</div><div class="rows">{rows}</div>
<div class="keys hide-sm"><div class="l">enter open · ^o jump · ^x dismiss</div><div class="l">prefix+d close</div></div></div>
<div class="prev">{pvs}</div></div>"""


def popup_open(cls="pop open"):
    ops = ""
    for i, a in enumerate(AGENTS):
        body = a.get("open") or (a["prev"] + ["", f'<span class="dim">› Ask {a["kind"]} to do anything</span>'])
        ops += f'<div class="op{" on" if i == 0 else ""}" data-i="{i}"><span class="ttl">{a["name"]}  <span class="dim">(prefix + d: back to the list)</span></span>{lines(body)}</div>'
    return f'<div class="{cls}">{ops}</div>'


def livify(html):
    return (html.replace('<span class="blu">⠿</span>', '<span class="blu spin">⠿</span>')
                .replace('<div class="l dim">✻ Coordinating four missions</div>', '')
                .replace('<span class="needs">', '<span class="needs blink">'))


def window(view="all"):
    return livify(f"""<div class="term" data-view="{view}" tabindex="0" aria-label="tmux window: chat with main, mission board and shell">
<div class="bar"><i></i><i></i><i></i><span>tmux-agents</span></div>
<div class="panes">{chat_pane()}{board_pane()}{shell_pane()}</div>
{status_bar()}{popup_list()}{popup_open()}</div>""")


def zoom(kind):
    if kind == "chat":
        inner, title = chat_pane(), "main · claude opus"
    elif kind == "board":
        inner, title = board_pane() + status_bar(), "tmux-agents board --watch"
    elif kind == "list":
        inner, title = popup_list("pop list z"), "prefix + a"
    else:
        inner, title = popup_open("pop open z"), "enter"
    return livify(f'<div class="term zoom" data-zoom="{kind}"><div class="bar"><i></i><i></i><i></i><span>{title}</span></div>{inner}</div>')


ICONS = {'list': '<path d="M4 6h16M4 12h16M4 18h16"/>', 'lanes': '<rect x="3" y="4" width="5" height="16" rx="1.5"/><rect x="10" y="4" width="5" height="11" rx="1.5"/><rect x="17" y="4" width="4" height="7" rx="1.5"/>', 'timeline': '<path d="M3 6h9M7 12h12M5 18h8"/>', 'details': '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M13 4v16M15.5 9h3M15.5 13h3"/>'}

# ---------------------------------------------------------------- strings
T = {
 "en": dict(
  lang="en", other="中文", other_href="zh.html", title="tmux-agents: direct a team of coding agents in tmux",
  desc="Run teams of coding agents on missions in real tmux panes. Talk to one main agent; the board shows the team; every helper is two keys away.",
  nav_guide="Guide", nav_install="Install", theme=["Auto", "Light", "Dark"],
  h1a="Direct a team of agents.", h1b="Talk to just one.",
  lede="tmux-agents runs coding agents on missions in real tmux panes. You chat with the main agent; the board shows the whole team; every helper is two keys away.",
  cta1="Install with your agent", cta2="See it on GitHub",
  tabs=["Your workspace", "<kbd>prefix a</kbd> Peek", "<kbd>enter</kbd> Step in"],
  hint="Try the keys: <kbd>a</kbd> peek · <kbd>↑</kbd><kbd>↓</kbd> choose · <kbd>enter</kbd> step in · <kbd>d</kbd>/<kbd>esc</kbd> back",
  caps=["<b>One window, three panes.</b> Your chat with the main, the live board beside it, your shell below.",
        "<b>prefix + a</b> lists every agent with a live preview. Read along without leaving your chat.",
        "<b>Enter</b> opens the agent's real pane. Answer, steer, then <b>prefix + d</b> and you are back with main."],
  inst_h="Install", inst_p="Let your coding agent do it, or run three commands yourself.",
  opt_a=("Agent", "your agent installs it"), opt_h=("Human", "you run the commands"),
  ask="Ask your coding agent", run="Run in your terminal", copy="Copy", copied="Copied ✓", selected="Selected, copy it",
  agent_note="It installs, configures tmux and permissions, then walks you through a quick start.",
  human_note="Then follow the installer's printed steps for tmux, PATH and Claude permissions.",
  needs="# needs tmux 3.2+, bash and fzf", dry="# --dry-run to see what it does first", prompt=INSTALL_EN,
  qs_h="Then, in your project",
  qs=[("tmux-agents start chain", "Opens a window for the team with the main agent ready."),
      ("tmux-agents board --watch", "Keeps the live board open in another pane."),
      ("prefix + a", "Give the main a goal, then peek at any helper or open its pane.")],
  quad_h="Calm by default. Everything within reach.",
  quad_p="Four moments from a real session: one conversation in front, the team one glance or two keys away.",
  cells=[("01", "Give the main a goal", "One conversation. It opens missions, picks the agent and model per role, and brings back only what needs you."),
         ("02", "Glance at the board", "Who is working, on what, and who is waiting. Only the one that needs you is loud."),
         ("03", "Peek without switching", "Press <kbd>prefix</kbd> <kbd>a</kbd> for every agent with a live preview of its pane."),
         ("04", "Step in, then step back", "<kbd>enter</kbd> opens the real pane. Answer, then <kbd>prefix</kbd> <kbd>d</kbd> and you are back with the main.")],
  away_h="Step away. Keep watching.",
  wb_tabs=["List", "Lanes", "Timeline", "Mission details"],
  wb_caps=["<b>List.</b> Every mission with its status, crew and latest note.",
           "<b>Lanes.</b> Needs you, Running, Ready for you, Done today. The lane that needs you is the loud one.",
           "<b>Timeline.</b> Who worked when in the last hour. Diamonds are decisions, dots are reports, a ring means someone needs you.",
           "<b>Mission details.</b> Goal, facts, team, the full history, docs and commits. Tap a teammate to see only their part."],
  wb_lbl="Switch the view · both screens follow",
  wb_note="This is the real board page with sample data. Click around.",
  away_p=["The read-only web board follows your missions on your laptop or your phone over Tailscale. Answer the main from anywhere with Remote Control.",
          "Opus plans, Codex builds, Haiku watches CI: set the agent and model per role and keep the main lean."],
  end_h="Start your first team", end_p="Same install, two ways.",
  foot=[("Guide", "docs/guide.md"), ("Configuration", "docs/reference/configuration/README.md"), ("Changelog", "CHANGELOG.md")],
  foot_rel="Releases", foot_tag="Local scripts on tmux. Plain-file state. MIT licensed.",
 ),
 "zh": dict(
  lang="zh-CN", other="English", other_href="index.html", title="tmux-agents：在 tmux 里指挥一支编程 agent 团队",
  desc="让编程 agent 在真实的 tmux pane 中组队推进任务。只和一个 main agent 对话；看板展示整个团队；每个助手都只隔两个按键。",
  nav_guide="指南", nav_install="安装", theme=["自动", "浅色", "深色"],
  h1a="指挥一支 agent 团队。", h1b="只需和一个对话。",
  lede="tmux-agents 让编程 agent 在真实的 tmux pane 中推进任务。你只和 main agent 对话；看板展示整个团队；每个助手都只隔两个按键。",
  cta1="让 agent 帮你安装", cta2="在 GitHub 上查看",
  tabs=["你的工作区", "<kbd>prefix a</kbd> 预览", "<kbd>enter</kbd> 介入"],
  hint="试试按键：<kbd>a</kbd> 预览 · <kbd>↑</kbd><kbd>↓</kbd> 选择 · <kbd>enter</kbd> 介入 · <kbd>d</kbd>/<kbd>esc</kbd> 返回",
  caps=["<b>一个窗口，三个 pane。</b>与 main 的对话、旁边的实时看板、下方的 shell。",
        "<b>prefix + a</b> 列出所有 agent 并实时预览。不离开对话也能跟进。",
        "<b>Enter</b> 打开 agent 真实的 pane。回答、调整方向，然后 <b>prefix + d</b> 回到 main。"],
  inst_h="安装", inst_p="交给你的编程 agent，或者自己运行三条命令。",
  opt_a=("Agent", "让 agent 帮你安装"), opt_h=("手动", "自己运行命令"),
  ask="对你的编程 agent 说", run="在终端中运行", copy="复制", copied="已复制 ✓", selected="已选中，请复制",
  agent_note="它会完成安装、配置 tmux 和权限，并带你走一遍快速上手。",
  human_note="然后按照安装器输出的步骤配置 tmux、PATH 和 Claude 权限。",
  needs="# 需要 tmux 3.2+、bash 和 fzf", dry="# 加 --dry-run 先看看它会做什么", prompt=INSTALL_ZH,
  qs_h="然后，在你的项目里",
  qs=[("tmux-agents start chain", "打开团队窗口，main agent 就位。"),
      ("tmux-agents board --watch", "在另一个 pane 中保持实时看板打开。"),
      ("prefix + a", "给 main 一个目标，然后预览任意助手，或打开它的 pane。")],
  quad_h="平时安静，需要时触手可及。",
  quad_p="来自真实会话的四个瞬间：面前只有一段对话，团队只隔一眼或两个按键。",
  cells=[("01", "把目标交给 main", "只有一段对话。它创建任务、按角色挑选 agent 和模型，只把需要你的事带回来。"),
         ("02", "看一眼看板", "谁在工作、在做什么、谁在等你。只有需要你的那一个会亮起来。"),
         ("03", "不切换也能预览", "按 <kbd>prefix</kbd> <kbd>a</kbd>，列出所有 agent 并实时预览它们的 pane。"),
         ("04", "介入，然后退出", "<kbd>enter</kbd> 打开真实的 pane。回答之后按 <kbd>prefix</kbd> <kbd>d</kbd>，就回到 main。")],
  away_h="离开工位，照样跟进。",
  wb_tabs=["列表", "泳道", "时间线", "任务详情"],
  wb_caps=["<b>列表。</b>每个任务的状态、成员和最新进展。",
           "<b>泳道。</b>需要你、进行中、等你确认、今日完成。只有需要你的那一栏会亮起来。",
           "<b>时间线。</b>过去一小时谁在什么时候工作。菱形是决定，圆点是汇报，圆环表示有人在等你。",
           "<b>任务详情。</b>目标、关键信息、团队、完整记录、文档和提交。点某个成员，只看他那部分。"],
  wb_lbl="切换视图 · 两个屏幕同步",
  wb_note="这是真实的看板页面，配了示例数据，可以随便点。",
  away_p=["只读的网页看板通过 Tailscale 在电脑或手机上跟进任务。用 Remote Control 随时回复 main。",
          "Opus 做规划、Codex 写代码、Haiku 跟进 CI：按角色配置 agent 和模型，让 main 保持精简。"],
  end_h="组建你的第一个团队", end_p="同样的安装，两种方式。",
  foot=[("指南", "docs/guide.md"), ("配置", "docs/reference/configuration/README.md"), ("更新日志", "CHANGELOG.md")],
  foot_rel="版本发布", foot_tag="运行在 tmux 上的本地脚本，状态保存在普通文件中，MIT 许可。",
 ),
}

# ---------------------------------------------------------------- CSS
CSS = r"""
.hdr .logo img{mix-blend-mode:normal;height:34px;width:auto}
:root{--bg:#f5f3fb;--ink:#17141f;--mute:#4f4a5e;--line:#d9d4e6;--card:#fff;--link:#5b21c4;--acc:#6a2fd6;--acc2:#0f8a7e;--glow:rgba(123,63,242,.16);--hdr:rgba(245,243,251,.82)}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]){--bg:#07060d;--ink:#f1ecff;--mute:#b4abc9;--line:#2a2540;--card:#13111e;--link:#c7a6ff;--acc:#b78bff;--acc2:#4fe0c8;--glow:rgba(160,90,255,.28);--hdr:rgba(7,6,13,.8)}}
:root[data-theme=dark]{--bg:#07060d;--ink:#f1ecff;--mute:#b4abc9;--line:#2a2540;--card:#13111e;--link:#c7a6ff;--acc:#b78bff;--acc2:#4fe0c8;--glow:rgba(160,90,255,.28);--hdr:rgba(7,6,13,.8)}
.logo-l{display:inline;mix-blend-mode:normal}.logo-d{display:none;mix-blend-mode:normal}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]) .logo-l{display:none}:root:not([data-theme=light]) .logo-d{display:inline}}
:root[data-theme=dark] .logo-l{display:none}:root[data-theme=dark] .logo-d{display:inline}
*{box-sizing:border-box}html{-webkit-text-size-adjust:100%;scroll-behavior:smooth;scroll-padding-top:70px}
body{margin:0;background:var(--bg);color:var(--ink);overflow-x:hidden;font:17px/1.6 system-ui,-apple-system,"Segoe UI","PingFang SC","Hiragino Sans GB",sans-serif}
img{max-width:100%}a{color:var(--link)}
.wrap{max-width:1180px;margin:auto;padding:0 20px}
kbd{font:600 .82em ui-monospace,Menlo,monospace;border:1px solid var(--line);border-bottom-width:2px;border-radius:6px;padding:0 5px;background:var(--card);color:var(--ink)}
/* header */
.hdr{position:sticky;top:0;z-index:20;background:var(--hdr);backdrop-filter:saturate(1.4) blur(12px);-webkit-backdrop-filter:saturate(1.4) blur(12px);border-bottom:1px solid transparent;transition:border-color .2s}
.hdr.scrolled{border-bottom-color:var(--line)}
.hdr .wrap{display:flex;align-items:center;gap:14px;height:60px}
.hdr .logo{display:flex;align-items:center}
.hdr nav{margin-left:auto;display:flex;align-items:center;gap:16px;font-size:14.5px}
.hdr nav a{color:var(--mute);text-decoration:none}.hdr nav a:hover{color:var(--ink)}
.seg{display:inline-flex;border:1px solid var(--line);border-radius:99px;padding:2px;background:var(--card)}
.seg button{font:600 12px system-ui,"PingFang SC",sans-serif;border:0;background:transparent;color:var(--mute);padding:4px 9px;border-radius:99px;cursor:pointer}
.seg button[aria-pressed=true]{background:var(--ink);color:var(--bg)}
.hdr .ib{background:var(--acc);color:#fff;padding:7px 13px;border-radius:9px;font-weight:650;text-decoration:none}
@media (max-width:760px){.hdr .hide-m{display:none}.hdr nav{gap:10px}}
/* hero */
.hero{background:radial-gradient(60% 45% at 50% 0%,var(--glow),transparent 70%);text-align:center;padding:44px 0 10px}
h1{font-size:clamp(34px,6.4vw,66px);line-height:1.06;letter-spacing:-.035em;margin:0 0 14px}
:lang(zh-CN) h1{letter-spacing:-.01em}
h1 em{font-style:normal;background:linear-gradient(90deg,var(--acc),var(--acc2));-webkit-background-clip:text;background-clip:text;color:transparent}
.lede{color:var(--mute);max-width:58ch;margin:0 auto 26px;font-size:clamp(16px,2.2vw,19px)}
.cta{display:flex;gap:10px;justify-content:center;flex-wrap:wrap;margin-bottom:34px}
.btn{padding:11px 18px;border-radius:10px;font-weight:650;text-decoration:none;border:1px solid var(--line);color:var(--ink);background:var(--card)}
.btn.p{background:var(--ink);color:var(--bg);border-color:var(--ink)}
.tabs{display:flex;gap:6px;justify-content:center;flex-wrap:wrap;margin:0 0 10px}
.tabs button{position:relative;overflow:hidden;font:600 13.5px system-ui,"PingFang SC",sans-serif;border:1px solid var(--line);background:var(--card);color:var(--mute);padding:8px 13px;border-radius:99px;cursor:pointer;white-space:nowrap}
.tabs button[aria-selected=true]{background:var(--acc);border-color:var(--acc);color:#fff}
.tabs button[aria-selected=true] kbd{background:transparent;color:#fff;border-color:rgba(255,255,255,.5)}
.tabs button.run:after{content:"";position:absolute;left:0;bottom:0;height:3px;width:100%;background:rgba(255,255,255,.75);transform-origin:left;animation:prog var(--tour) linear forwards}
@keyframes prog{from{transform:scaleX(0)}to{transform:scaleX(1)}}
.hint{font-size:13px;color:var(--mute);margin:0 0 14px}
@media (hover:none){.hint{display:none}}
.stage .tw{max-width:1120px;margin:0 auto}
.cap{min-height:3.2em;color:var(--mute);margin:16px auto 0;max-width:60ch;font-size:15.5px}.cap b{color:var(--ink)}
@media (max-width:640px){.tabs{flex-wrap:nowrap;overflow-x:auto;justify-content:flex-start;scrollbar-width:none;margin:0 -20px 12px;padding:0 20px;scroll-snap-type:x mandatory}.tabs::-webkit-scrollbar{display:none}.tabs button{scroll-snap-align:start;flex:0 0 auto}}
/* terminal live bits */
.term{--t-dim:#b6becd;--t-faint:#8e97a8;outline:none}
.term:focus-visible{box-shadow:0 0 0 3px var(--acc),0 30px 80px -30px rgba(0,0,0,.55)}
.term .pop{display:block;visibility:hidden;opacity:0;transform:scale(.97);transition:opacity .15s ease,transform .15s ease,visibility 0s linear .15s}
.term .pop.list{display:grid}
.term[data-view=list] .pop.list,.term[data-view=open] .pop.open{visibility:visible;opacity:1;transform:none;transition:opacity .15s ease,transform .15s ease}
.term .pop .ttl{white-space:nowrap}
.term .pv,.term .op{display:none}.term .pv.on,.term .op.on{display:block}
.term.zoom .prev,.term.zoom .pop.open{display:grid;align-items:start}.term.zoom .pv,.term.zoom .op{display:block;grid-row:1;grid-column:1;visibility:hidden}.term.zoom .pv.on,.term.zoom .op.on{visibility:inherit}
.term .op .ttl{position:absolute;top:-.8em;left:14px;background:var(--t-bg);padding:0 6px}
.term .row{cursor:pointer}
.term .rows .cur{background:#3b4252}
.term .cursor{background:#e7c7cf}
.term .star{display:inline-block;animation:breathe 2.4s ease-in-out infinite}
@keyframes breathe{50%{opacity:.35}}
.term .needs.blink{animation:blink .9s steps(2) 3 .8s}
@keyframes blink{50%{opacity:.3}}
.term .youl{display:block;background:#444b5b;margin:0 -14px;padding:2px 14px}
.term .after{transition:opacity .3s}
.term .type.typing:after{content:"▌";color:#e7c7cf}
/* zoomed quad cells */
.term.zoom .pane{border:0!important;padding:12px 14px}
.term.zoom .pop{position:relative;inset:auto;visibility:visible;opacity:1;transform:none;box-shadow:none;border:0;margin:0}
.term.zoom .pop.list{grid-template-columns:44% 1fr;padding:12px 10px;gap:10px}
.term.zoom .pop.open{padding:22px 14px 14px}
.term.zoom .pop .ttl{background:var(--t-bg)}
.term.zoom .pop.list>.ttl{display:none}
.term.zoom .op .ttl{position:static;display:block;padding:0;margin:-10px 0 8px;color:var(--t-dim)}
/* narrow window: one pane per tab */
@container (max-width:440px){
 .term[data-view=chat] .pane.board,.term[data-view=board] .pane.chat{display:none}
 .term.zoom .pop.list{grid-template-columns:1fr}
}
/* install */
.inst{padding:56px 0 10px;text-align:center}
.inst h2,.quad-h h2,.away h2{font-size:clamp(26px,4vw,38px);letter-spacing:-.025em;margin:0 0 6px}
.inst>p{color:var(--mute);margin:0 0 18px}
.ibox{max-width:720px;margin:0 auto;text-align:left;background:var(--card);border:1px solid var(--line);border-radius:16px;overflow:hidden}
.ibox .opts{display:flex;border-bottom:1px solid var(--line)}
.ibox .opts button{flex:1;font:650 14.5px system-ui,"PingFang SC",sans-serif;padding:12px 10px;border:0;background:transparent;color:var(--mute);cursor:pointer;border-bottom:3px solid transparent}
.ibox .opts button small{display:block;font-weight:500;font-size:12px;opacity:.9}
.ibox .opts button{background:color-mix(in srgb,var(--ink) 5%,var(--bg))}
.ibox .opts button[aria-selected=false]{box-shadow:inset 0 -1px 0 var(--line)}
.ibox .opts button[aria-selected=true]{color:var(--acc);background:var(--card);border-bottom-color:var(--acc)}
.ibox .opts button[aria-selected=true] small{color:var(--mute)}
.ibox .pane{padding:16px 18px}.ibox .pane[hidden]{display:none}
.ibox .row{display:flex;justify-content:space-between;align-items:center;gap:10px;margin-bottom:8px;font:700 12px system-ui,"PingFang SC",sans-serif;letter-spacing:.08em;text-transform:uppercase;color:var(--acc)}
.ibox .row button{font:600 12.5px system-ui,"PingFang SC",sans-serif;letter-spacing:0;text-transform:none;border:1px solid var(--line);background:transparent;color:var(--ink);border-radius:8px;padding:5px 10px;cursor:pointer;min-width:64px}
.ibox pre{margin:0;white-space:pre-wrap;word-break:break-word;font:13.5px/1.6 ui-monospace,Menlo,monospace;color:var(--ink)}
.ibox pre .c{color:var(--mute)}
.ibox .note{margin:10px 0 0;color:var(--mute);font-size:13.5px}
.qs{max-width:720px;margin:26px auto 0;text-align:left}
.qs h3{font-size:14px;letter-spacing:.06em;text-transform:uppercase;color:var(--mute);margin:0 0 10px;text-align:center}
.qs ol{list-style:none;margin:0;padding:0;display:grid;gap:8px;counter-reset:q}
.qs li{counter-increment:q;display:grid;grid-template-columns:28px 1fr;gap:2px 10px;align-items:baseline;background:var(--card);border:1px solid var(--line);border-radius:12px;padding:10px 14px}
.qs li:before{content:counter(q);grid-row:1/3;font:700 13px ui-monospace,Menlo,monospace;color:#fff;background:var(--acc);border-radius:50%;width:24px;height:24px;display:grid;place-items:center}
.qs code{font:600 13.5px ui-monospace,Menlo,monospace}.qs span{color:var(--mute);font-size:14.5px}
/* quad */
.quad-h{text-align:center;padding:70px 0 10px}.quad-h p{color:var(--mute);margin:0 auto;max-width:56ch}
.quad{display:grid;grid-template-columns:1fr 1fr;gap:22px;padding:30px 0 40px}
.cell{background:var(--card);border:1px solid var(--line);border-radius:18px;padding:18px;display:flex;flex-direction:column;gap:14px;min-width:0}
.cell .n{font:700 12px ui-monospace,Menlo,monospace;color:var(--acc);letter-spacing:.06em}
.cell h3{margin:2px 0 4px;font-size:21px;letter-spacing:-.01em}.cell p{margin:0;color:var(--mute);font-size:15.5px}
.cell .tw{margin-top:auto}
.wb{padding:50px 0 30px;text-align:center}.wb-h p{color:var(--mute);max-width:62ch;margin:6px auto}.wb h2{font-size:clamp(26px,4vw,38px);letter-spacing:-.025em;margin:0 0 6px}
.wb-ctl{margin:26px 0 22px}
.wb-lbl{margin:0 0 10px;font:700 12px system-ui,"PingFang SC",sans-serif;letter-spacing:.08em;text-transform:uppercase;color:var(--acc)}
.wb-tabs{display:inline-flex;gap:4px;padding:5px;border-radius:16px;background:var(--card);border:1px solid var(--line);box-shadow:0 14px 34px -14px rgba(70,30,160,.4)}
.wb-tabs button{display:flex;align-items:center;gap:8px;font:650 15px system-ui,"PingFang SC",sans-serif;border:0;background:transparent;color:var(--mute);padding:10px 18px;border-radius:11px;cursor:pointer;transition:background .15s,color .15s}
.wb-tabs button:hover{background:color-mix(in srgb,var(--acc) 10%,transparent);color:var(--ink)}
.wb-tabs button[aria-selected=true]{background:var(--acc);color:#fff;box-shadow:0 6px 16px -6px var(--acc)}
.wb-tabs svg{width:17px;height:17px;fill:none;stroke:currentColor;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}
@media (max-width:520px){.wb-tabs{display:grid;grid-template-columns:1fr 1fr;width:100%}.wb-tabs button{justify-content:center;padding:10px 8px;font-size:14px}}
.wb-stage{display:grid;grid-template-columns:minmax(0,1fr) 300px;gap:28px;align-items:end;text-align:left}
.browser{border:1px solid var(--line);border-radius:14px;overflow:hidden;background:var(--card);box-shadow:0 30px 70px -35px rgba(40,20,90,.45)}
.bbar{display:flex;align-items:center;gap:7px;padding:9px 12px;border-bottom:1px solid var(--line);background:color-mix(in srgb,var(--ink) 4%,var(--card))}
.bbar i{width:11px;height:11px;border-radius:50%;background:var(--line)}.bbar span{margin:0 auto;font:12px ui-monospace,Menlo,monospace;color:var(--mute);background:var(--bg);padding:3px 14px;border-radius:7px}
.bview{height:600px;overflow:hidden;position:relative}.bview iframe{border:0;width:1200px;height:calc(600px/var(--s,1));transform:scale(var(--s,1));transform-origin:0 0;display:block}
.phone2{width:300px;height:620px;border-radius:44px;padding:11px;background:#17141f;box-shadow:0 30px 70px -30px rgba(40,20,90,.5)}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]) .phone2{background:#2c2938;box-shadow:inset 0 0 0 1px #4a4560,0 30px 80px -30px rgba(160,90,255,.35)}}
:root[data-theme=dark] .phone2{background:#2c2938;box-shadow:inset 0 0 0 1px #4a4560,0 30px 80px -30px rgba(160,90,255,.35)}
.pview{width:278px;height:598px;border-radius:34px;overflow:hidden;background:var(--bg)}.pview iframe{border:0;width:375px;height:807px;transform:scale(.7413);transform-origin:0 0;display:block}
.wb-note{font-size:13px;color:var(--mute);margin:4px 0 0}
@media (max-width:900px){.wb-stage{grid-template-columns:1fr;justify-items:center}.browser{display:none}}
.end{padding:20px 0 70px}
footer{border-top:1px solid var(--line);padding:26px 0 40px;color:var(--mute);font-size:14px}
footer .wrap{display:flex;flex-wrap:wrap;gap:10px 22px;align-items:center}
footer a{color:var(--mute)}footer .sp{margin-left:auto}
@media (max-width:900px){.quad{grid-template-columns:1fr}.away{grid-template-columns:1fr}footer .sp{margin-left:0;width:100%}}
footer .seg{margin-left:auto}@media (max-width:900px){footer .seg{margin-left:0}}
body:before{content:"";position:fixed;inset:-10%;z-index:-1;pointer-events:none;background:
 radial-gradient(38% 34% at calc(10% + 62%*var(--p,0)) calc(16% + 44%*var(--p,0)),color-mix(in srgb,var(--acc) 15%,transparent),transparent 70%),
 radial-gradient(34% 30% at calc(92% - 70%*var(--p,0)) calc(55% - 32%*var(--p,0)),color-mix(in srgb,var(--acc2) 13%,transparent),transparent 70%),
 radial-gradient(30% 28% at calc(28% + 48%*var(--p,0)) calc(92% - 58%*var(--p,0)),color-mix(in srgb,var(--acc) 10%,transparent),transparent 70%)}
body:after{content:"";position:fixed;inset:0;z-index:-1;pointer-events:none;opacity:.8;background:radial-gradient(color-mix(in srgb,var(--ink) 18%,transparent) 1px,transparent 1.6px) 0 0/22px 22px;
 -webkit-mask-image:radial-gradient(75% 65% at 50% 35%,#000 20%,transparent);mask-image:radial-gradient(75% 65% at 50% 35%,#000 20%,transparent)}
@media (prefers-reduced-motion:reduce){*{animation:none!important;transition:none!important;scroll-behavior:auto!important}}
"""

# ---------------------------------------------------------------- JS
JS = r"""<script>
(()=>{
const R=document.documentElement,TK='ta-theme',IK='ta-install',RM=matchMedia('(prefers-reduced-motion: reduce)').matches;
// theme: auto | light | dark
function setTheme(m){if(m==='auto')delete R.dataset.theme;else R.dataset.theme=m;syncTheme();localStorage.setItem(TK,m);
 document.querySelectorAll('[data-theme-set]').forEach(b=>b.setAttribute('aria-pressed',b.dataset.themeSet===m))}
setTheme(localStorage.getItem(TK)||'auto');
function frames(){return document.querySelectorAll('.wb iframe')}
function post(m){frames().forEach(f=>f.contentWindow&&f.contentWindow.postMessage(m,location.origin))}
function syncTheme(){post({theme:R.dataset.theme||'auto'})}
document.addEventListener('click',e=>{const b=e.target.closest('[data-theme-set]');if(b)setTheme(b.dataset.themeSet)});
// header border on scroll
const hdr=document.querySelector('.hdr');addEventListener('scroll',()=>hdr.classList.toggle('scrolled',scrollY>8),{passive:true});
// scroll-linked background
if(!RM){let q=0;const up=()=>{q=0;const h=document.documentElement.scrollHeight-innerHeight;R.style.setProperty('--p',h>0?(scrollY/h).toFixed(4):0)};
 addEventListener('scroll',()=>{if(!q)q=requestAnimationFrame(up)},{passive:true});up()}
// web board demo
frames().forEach(f=>f.addEventListener('load',syncTheme));
const bv=document.querySelector('.bview');if(bv)new ResizeObserver(()=>bv.style.setProperty('--s',Math.min(1,bv.clientWidth/1200))).observe(bv);
document.querySelectorAll('[data-wb]').forEach(b=>b.addEventListener('click',()=>{const v=b.dataset.wb;
 document.querySelectorAll('[data-wb]').forEach(x=>x.setAttribute('aria-selected',x===b));
 document.querySelectorAll('[data-wbcap]').forEach(c=>c.hidden=c.dataset.wbcap!==v);
 if(v==='details'){post({mode:'lanes'});setTimeout(()=>post({open:'M4'}),120)}else post({mode:v})}));
// spinners and elapsed timers
const F='⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏';let f=0;
if(!RM)setInterval(()=>{f=(f+1)%F.length;document.querySelectorAll('.spin').forEach(s=>s.textContent=F[f])},100);
setInterval(()=>document.querySelectorAll('.elapsed').forEach(el=>{const s=++el.dataset.s;el.textContent=Math.floor(s/60)+'m '+(s%60)+'s'}),1000);
// popup cursor
function setCur(root,i){const rows=root.querySelectorAll('.row');if(!rows.length)return;i=(i+rows.length)%rows.length;
 rows.forEach(r=>r.classList.toggle('cur',+r.dataset.i===i));root.querySelectorAll('.pv,.op').forEach(p=>p.classList.toggle('on',+p.dataset.i===i));root.dataset.cur=i}
// stage: tabs, tour, keys
const stage=document.querySelector('.stage'),term=stage.querySelector('.term'),tabs=[...stage.querySelectorAll('[role=tab]')];
const V=tabs.map(t=>t.dataset.show),TOUR=5600;let tourOn=!RM,timer=null,inView=false;
R.style.setProperty('--tour',TOUR+'ms');
function show(v,user){term.dataset.view=v;tabs.forEach(t=>{const on=t.dataset.show===v;t.setAttribute('aria-selected',on);t.tabIndex=on?0:-1;t.classList.remove('run')});
 stage.querySelectorAll('[data-caption]').forEach(c=>c.hidden=c.dataset.caption!==v);
 if(v==='open')typeOnce(term);
 if(user)stopTour();else if(tourOn){const t=tabs[V.indexOf(v)];void t.offsetWidth;t.classList.add('run')}}
function stopTour(){tourOn=false;clearTimeout(timer);tabs.forEach(t=>t.classList.remove('run'))}
function tick(){if(!tourOn||!inView)return;const t=tabs[V.indexOf(term.dataset.view)];if(t&&!t.classList.contains('run')){t.classList.add('run')}
 timer=setTimeout(()=>{if(!tourOn||!inView)return;show(V[(V.indexOf(term.dataset.view)+1)%V.length]);tick()},TOUR)}
new IntersectionObserver(es=>{inView=es[0].isIntersecting;clearTimeout(timer);if(inView&&tourOn){tabs.forEach(t=>t.classList.remove('run'));tick()}},{threshold:.4}).observe(term);
stage.addEventListener('mouseenter',()=>{if(tourOn){clearTimeout(timer);tabs.forEach(t=>t.classList.remove('run'))}});
stage.addEventListener('mouseleave',()=>{if(tourOn&&inView)tick()});
tabs.forEach(t=>t.addEventListener('click',()=>show(t.dataset.show,true)));
stage.querySelector('[role=tablist]').addEventListener('keydown',e=>{const i=tabs.indexOf(document.activeElement);if(i<0)return;
 const d={ArrowRight:1,ArrowLeft:-1}[e.key];if(!d)return;e.preventDefault();const n=tabs[(i+d+tabs.length)%tabs.length];n.focus();show(n.dataset.show,true)});
term.addEventListener('click',e=>{const r=e.target.closest('.row');if(r){setCur(term,+r.dataset.i);stopTour()}});
document.addEventListener('keydown',e=>{if(e.metaKey||e.ctrlKey||e.altKey||/INPUT|TEXTAREA|SELECT/.test(e.target.tagName))return;
 if(!inView||e.target.closest('[role=tablist]'))return;const v=term.dataset.view,k=e.key;let hit=true;
 if(k>='1'&&k<=String(V.length))show(V[+k-1],true);
 else if(k==='a')show('list',true);
 else if(k==='Enter'&&v==='list')show('open',true);
 else if((k==='d'||k==='Escape')&&(v==='list'||v==='open'))show(v==='open'?'list':'all',true);
 else if(v==='list'&&(k==='ArrowDown'||k==='j'))setCur(term,+(term.dataset.cur||0)+1);
 else if(v==='list'&&(k==='ArrowUp'||k==='k'))setCur(term,+(term.dataset.cur||0)-1);
 else hit=false;
 if(hit){e.preventDefault();stopTour()}});
// typing in the opened pane (once per pane)
function typeOnce(root){const op=root.querySelector('.op.on');if(!op||op.dataset.typed)return;const t=op.querySelector('.type'),a=op.querySelector('.after');
 op.dataset.typed=1;if(!t||RM)return;const full=t.dataset.text;t.textContent='';t.classList.add('typing');if(a)a.style.opacity=0;let i=0;
 const iv=setInterval(()=>{t.textContent=full.slice(0,++i);if(i>=full.length){clearInterval(iv);t.classList.remove('typing');setTimeout(()=>{if(a)a.style.opacity=1},350)}},45)}
// zoomed cells: play once in view
const zio=new IntersectionObserver(es=>es.forEach(en=>{if(!en.isIntersecting)return;zio.unobserve(en.target);const z=en.target,k=z.dataset.zoom;
 if(k==='list'&&!RM){let i=0;const iv=setInterval(()=>{i++;setCur(z,i);if(i>=4){clearInterval(iv);setCur(z,0)}},1500)}
 if(k==='open')typeOnce(z)}),{threshold:.5});
document.querySelectorAll('.term.zoom').forEach(z=>zio.observe(z));
// install tabs + copy
function setOpt(box,id){box.querySelectorAll('[data-pane]').forEach(b=>{const on=b.dataset.pane.endsWith(id);b.setAttribute('aria-selected',on);document.getElementById(b.dataset.pane).hidden=!on})}
const saved=localStorage.getItem(IK)||'agent';document.querySelectorAll('[data-tabs]').forEach(b=>setOpt(b,saved));
document.addEventListener('click',async e=>{const t=e.target.closest('[data-pane]');
 if(t){const id=t.dataset.pane.split('-').pop();localStorage.setItem(IK,id);document.querySelectorAll('[data-tabs]').forEach(b=>setOpt(b,id));return}
 const b=e.target.closest('[data-copy]');if(!b)return;const pre=b.closest('.pane').querySelector('pre');
 const txt=[...pre.childNodes].map(n=>n.nodeType===3?n.textContent:(n.classList&&n.classList.contains('c')?'':n.textContent)).join('').replace(/[ \t]+$/gm,'').replace(/^\n+/,'');
 const lbl=b.dataset.label||(b.dataset.label=b.textContent);
 try{await navigator.clipboard.writeText(txt);b.textContent=b.dataset.ok}catch{const r=document.createRange();r.selectNodeContents(pre);const s=getSelection();s.removeAllRanges();s.addRange(r);b.textContent=b.dataset.sel}
 setTimeout(()=>b.textContent=lbl,2000)});
})();
</script>"""


def install(s, idp):
    human = f"""<span class="c">{s["needs"]}</span>
git clone {GH}.git
cd tmux-agents
./install.sh   <span class="c">{s["dry"]}</span>"""
    return f"""<div class="ibox" data-tabs>
<div class="opts" role="tablist">
<button role="tab" aria-selected="true" data-pane="{idp}-agent">{s["opt_a"][0]}<small>{s["opt_a"][1]}</small></button>
<button role="tab" aria-selected="false" data-pane="{idp}-human">{s["opt_h"][0]}<small>{s["opt_h"][1]}</small></button></div>
<div class="pane" id="{idp}-agent" role="tabpanel"><div class="row"><span>{s["ask"]}</span><button data-copy data-ok="{s["copied"]}" data-sel="{s["selected"]}">{s["copy"]}</button></div>
<pre>{s["prompt"]}</pre><p class="note">{s["agent_note"]}</p></div>
<div class="pane" id="{idp}-human" role="tabpanel" hidden><div class="row"><span>{s["run"]}</span><button data-copy data-ok="{s["copied"]}" data-sel="{s["selected"]}">{s["copy"]}</button></div>
<pre>{human}</pre><p class="note">{s["human_note"]}</p></div></div>"""


def page(s):
    views = ["all", "list", "open"]
    tabs = "".join(f'<button role="tab" data-show="{v}" aria-selected="{str(i == 0).lower()}" tabindex="{0 if i == 0 else -1}">{t}</button>' for i, (v, t) in enumerate(zip(views, s["tabs"])))
    caps = "".join(f'<p class="cap" data-caption="{v}" aria-live="polite"{"" if i == 0 else " hidden"}>{c}</p>' for i, (v, c) in enumerate(zip(views, s["caps"])))
    cells = "".join(f'<article class="cell"><div><span class="n">{n}</span><h3>{t}</h3><p>{p}</p></div><div class="tw">{zoom(k)}</div></article>'
                    for (n, t, p), k in zip(s["cells"], ["chat", "board", "list", "open"]))
    qs = "".join(f"<li><code>{c}</code><span>{d}</span></li>" for c, d in s["qs"])
    foot = "".join(f'<a href="{GH}/blob/main/{p}">{t}</a>' for t, p in s["foot"])
    theme = "".join(f'<button data-theme-set="{m}" aria-pressed="false">{l}</button>' for m, l in zip(["auto", "light", "dark"], s["theme"]))
    logo = '<img class="logo-l" src="assets/lockup-light.png" alt="tmux-agents" width="150"><img class="logo-d" src="assets/lockup-dark.png" alt="tmux-agents" width="150">'
    body = f"""<header class="hdr"><div class="wrap"><a class="logo" href="#">{logo}</a>
<nav><a class="hide-m" href="{GH}/blob/main/docs/guide.md">{s["nav_guide"]}</a><a class="hide-m" href="{GH}">GitHub</a><a href="{s["other_href"]}" lang="{"zh-CN" if s["lang"] == "en" else "en"}">{s["other"]}</a>
<span class="seg hide-m" role="group" aria-label="Theme">{theme}</span><a class="ib" href="#install">{s["nav_install"]}</a></nav></div></header>
<main>
<section class="hero"><div class="wrap">
<h1>{s["h1a"]}<br><em>{s["h1b"]}</em></h1>
<p class="lede">{s["lede"]}</p>
<div class="cta"><a class="btn p" href="#install">{s["cta1"]}</a><a class="btn" href="{GH}">{s["cta2"]}</a></div>
<div class="stage"><div class="tabs" role="tablist" aria-label="Views">{tabs}</div>
<p class="hint">{s["hint"]}</p>
<div class="tw">{window()}</div>{caps}</div></div></section>
<div class="wrap">
<section class="inst" id="install"><h2>{s["inst_h"]}</h2><p>{s["inst_p"]}</p>{install(s, "top")}
<div class="qs"><h3>{s["qs_h"]}</h3><ol>{qs}</ol></div></section>
<section class="quad-h" id="how"><h2>{s["quad_h"]}</h2><p>{s["quad_p"]}</p></section>
<section class="quad">{cells}</section>
<section class="wb" id="web"><div class="wb-h"><h2>{s["away_h"]}</h2>{"".join(f"<p>{p}</p>" for p in s["away_p"])}</div>
<div class="wb-ctl"><p class="wb-lbl">{s["wb_lbl"]}</p><div class="wb-tabs" role="tablist" aria-label="Board views">{"".join(f'<button role="tab" data-wb="{v}" aria-selected="{str(v == "lanes").lower()}"><svg viewBox="0 0 24 24" aria-hidden="true">{ICONS[v]}</svg>{t}</button>' for v, t in zip(["list", "lanes", "timeline", "details"], s["wb_tabs"]))}</div></div>
<div class="wb-stage"><div class="browser"><div class="bbar"><i></i><i></i><i></i><span>tmux-agents.clooney.io</span></div><div class="bview"><iframe src="board.html?mode=lanes" title="Mission board, desktop" loading="lazy"></iframe></div></div>
<div class="phone2"><div class="pview"><iframe src="board.html?mode=lanes" title="Mission board, phone" loading="lazy"></iframe></div></div></div>
{"".join(f'<p class="cap wb-cap" data-wbcap="{v}" aria-live="polite"{"" if v == "lanes" else " hidden"}>{c}</p>' for v, c in zip(["list", "lanes", "timeline", "details"], s["wb_caps"]))}
<p class="wb-note">{s["wb_note"]}</p></section>
<section class="inst end"><h2>{s["end_h"]}</h2><p>{s["end_p"]}</p>{install(s, "end")}</section>
</div></main>
<footer><div class="wrap"><b>tmux-agents</b><a href="{GH}/releases/latest">{VERSION}</a>{foot}<a href="{GH}/releases">{s["foot_rel"]}</a><a href="{GH}">GitHub</a><span class="seg" role="group" aria-label="Theme">{theme}</span><span class="sp">{s["foot_tag"]}</span></div></footer>"""
    return f"""<!doctype html><html lang="{s["lang"]}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{s["title"]}</title><meta name="description" content="{s["desc"]}">
<link rel="icon" type="image/png" sizes="32x32" href="assets/favicon-32.png">
<link rel="apple-touch-icon" href="assets/apple-touch-icon.png">
<link rel="canonical" href="{BASE}{'zh.html' if s['lang'] == 'zh-CN' else ''}">
<meta property="og:type" content="website"><meta property="og:site_name" content="tmux-agents">
<meta property="og:title" content="{s['title']}"><meta property="og:description" content="{s['desc']}">
<meta property="og:url" content="{BASE}{'zh.html' if s['lang'] == 'zh-CN' else ''}">
<meta property="og:image" content="{BASE}assets/og.png"><meta property="og:image:width" content="1200"><meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image"><meta name="twitter:title" content="{s['title']}">
<meta name="twitter:description" content="{s['desc']}"><meta name="twitter:image" content="{BASE}assets/og.png">
<style>{TERM}{CSS}</style></head><body>{body}{JS}</body></html>"""



def build():
    out = SITE / "_out"
    if out.exists():
        shutil.rmtree(out)
    out.mkdir()
    for language, filename in (("en", "index.html"), ("zh", "zh.html")):
        (out / filename).write_text(page(T[language]), encoding="utf-8")
    (out / "board.html").write_text(board_page(), encoding="utf-8")
    shutil.copytree(SITE / "assets", out / "assets", dirs_exist_ok=True)
    shutil.copyfile(SITE / "CNAME", out / "CNAME")
    print("Built site/_out")


if __name__ == "__main__":
    build()

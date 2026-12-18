#!/usr/bin/env python3
"""Read-only loopback mission board; the CLI owns snapshot collection."""
import html
import json
import os
import posixpath
import stat
import time
import re
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from socketserver import TCPServer
from urllib.parse import parse_qs, unquote, urlencode, urlsplit

PAGE = r'''<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Mission board</title>
<style>
.helper-usage{font-size:.85em;color:var(--muted);white-space:nowrap}.helper-usage.full{font-weight:600;color:var(--ink)}
:root{color-scheme:light;--needs-solid:#8f1a13;--needs-on:#fff;--lane-run:#dceee2;--lane-ready:#e3e7f8;--lane-done:#e4e9ef;--role-main:#624300;--role-main-bg:#fff0cf;--role-designer:#47308a;--role-designer-bg:#ece6f7;--role-interface:#123e82;--role-interface-bg:#e1ecff;--role-worker:#07552c;--role-worker-bg:#e2f2e8;--role-reviewer:#73305b;--role-reviewer-bg:#f7e5ef;--role-runner:#344454;--role-runner-bg:#e7edf4;--role-researcher:#07515b;--role-researcher-bg:#ddf2f5;--bg:#f5f7fa;--panel:#fff;--ink:#0d1117;--muted:#424a53;--line:#c5cdd7;--track:#e9eef4;--accent:#083f94;--needs:#8f1a13;--needs-bg:#ffebe9;--run:#07552c;--run-bg:#e2f2e8;--design:#47308a;--design-bg:#ece6f7;--h0:#a35a00;--h1:#00708a;--h2:#5b4bd1;--h3:#1a7f37}
:root[data-theme=dark]{color-scheme:dark;--needs-solid:#ffb3a8;--needs-on:#2a0703;--lane-run:#142d20;--lane-ready:#20243e;--lane-done:#202832;--role-main:#f2cf86;--role-main-bg:#33270f;--role-designer:#c9b6ff;--role-designer-bg:#261f3d;--role-interface:#a8c9ff;--role-interface-bg:#172945;--role-worker:#7fdca6;--role-worker-bg:#16301f;--role-reviewer:#f0b5d8;--role-reviewer-bg:#371c2c;--role-runner:#bdcbdc;--role-runner-bg:#222d3b;--role-researcher:#8bdddf;--role-researcher-bg:#123137;--bg:#0b0f14;--panel:#111821;--ink:#e6edf3;--muted:#b7c3d0;--line:#3c4a59;--track:#1c2835;--accent:#9cbcff;--needs:#ffb3a8;--needs-bg:#2e1214;--run:#7fdca6;--run-bg:#16301f;--design:#c9b6ff;--design-bg:#261f3d;--h0:#ffb454;--h1:#5ccfe6;--h2:#a99cff;--h3:#7ee787}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.5 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif}button,select{font:inherit;color:inherit}button{cursor:pointer}button:focus-visible,select:focus-visible,summary:focus-visible{outline:3px solid var(--accent);outline-offset:3px}button,select{border:1px solid var(--line);background:var(--panel);border-radius:6px;padding:8px 12px}a{color:var(--accent)}h1,h2,h3,p{margin:0}h1{font-size:21px;letter-spacing:-.03em}h2{font-size:17px}h3{font-size:15px}header{max-width:1440px;margin:auto;padding:18px 20px 12px;border-bottom:2px solid var(--ink)}.top,.controls,.toggles{display:flex;align-items:center;gap:12px;flex-wrap:wrap}.top{justify-content:space-between}.controls{margin-top:14px;justify-content:space-between}.seg{display:flex;border:1px solid var(--ink);border-radius:7px;overflow:hidden}.seg button{border:0;border-radius:0;background:transparent;font-size:13px;font-weight:650;padding:8px 12px}.seg button+button{border-left:1px solid var(--line)}.seg button[aria-pressed=true]{background:var(--ink);color:var(--bg)}.toggles{font-size:13px;margin-top:12px;color:var(--muted)}#status{font-size:12px;color:var(--muted);margin-top:8px}.app{max-width:1440px;margin:auto;padding:0 20px 50px}main{min-width:0}section{margin:24px 0}.project-head{display:flex;gap:10px;align-items:baseline;margin-bottom:8px}.meta,time{font-size:12px;color:var(--muted)}time,.id,.code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-variant-numeric:tabular-nums}.id{font-size:13px}.mission{--status-ink:var(--muted);display:grid;grid-template-columns:50px minmax(0,1fr) auto;gap:3px 10px;border-bottom:1px solid var(--line);padding:11px 0;min-width:0;overflow-wrap:anywhere}.mission[data-status=active]{--status-ink:var(--run)}.mission[data-status=design],.mission[data-status=plan-ready],.mission[data-status=ready-to-push]{--status-ink:var(--design)}.mission[data-status=needs]{--status-ink:var(--needs)}.mission-head{display:contents}.mission-head>.id{grid-column:1;grid-row:1/3;align-self:start;border-left:3px solid var(--status-ink);padding-left:8px;color:var(--status-ink);font-weight:700}.mission-title{grid-column:2;grid-row:1;font-size:15px;text-align:left;font-weight:650;border:0;background:none;padding:0;min-width:0;color:var(--ink);line-height:1.4}.mission-title:hover{text-decoration:underline}.mission-head>time{grid-column:3;grid-row:1;white-space:nowrap;padding-top:1px}.chip{display:inline-block;flex-shrink:0;font-size:11px;font-weight:650;padding:1px 6px;border-radius:4px;background:var(--track);color:var(--muted)}.chip.active{background:var(--run-bg);color:var(--run)}.chip.design,.chip.plan-ready,.chip.ready-to-push{background:var(--design-bg);color:var(--design)}.chip.needs{background:var(--needs-bg);color:var(--needs)}.mission-summary{margin:0;color:var(--muted);font-size:12px;min-width:0;flex:1;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}.mission-meta{grid-column:2/4;display:flex;gap:8px;align-items:center;min-width:0}.mission>details,.mission>.meta{grid-column:2/4}.crew-dots{display:flex;gap:5px;flex-shrink:0}.avatar{--role-ink:var(--muted);--role-bg:var(--track);position:relative;flex-shrink:0;width:24px;height:24px;padding:0;border:1px solid var(--role-ink);border-radius:50%;font-size:10px;font-weight:750;color:var(--role-ink);background:var(--role-bg)}.avatar.done,.avatar.gone{border-style:dashed}.avatar.working::after{content:"";position:absolute;right:-2px;bottom:-2px;width:7px;height:7px;border:2px solid var(--panel);border-radius:50%;background:var(--run)}.avatar.needs-you{outline:2px solid var(--needs);outline-offset:2px}.done-fold{margin:12px 0 0}.done-fold>summary{font-size:13px;font-weight:650;color:var(--muted)}.earlier-toggle{border:0;background:none;color:var(--muted);padding:10px 0;text-align:left;font-size:13px}.agent-info{position:fixed;z-index:30;bottom:18px;left:50%;transform:translateX(-50%);width:max-content;max-width:calc(100% - 28px);padding:12px;background:var(--panel);border:2px solid var(--line);border-radius:9px;box-shadow:0 4px 24px #0003;overflow-wrap:anywhere}.agent-info p{margin:0 0 8px;font-size:13px}.person-heading{display:flex;align-items:center;gap:8px}.person-heading details{flex:1;min-width:0}
.needs-block{border:2px solid var(--needs);background:var(--needs-bg);border-radius:10px;padding:16px;margin:20px 0}.needs-block h2{color:var(--needs);margin-bottom:8px}.ask-button{display:block;text-align:left;width:100%;border:0;background:none;padding:8px 0}.ask-button strong{display:block;font-size:18px;line-height:1.4}.ask-button span{display:block;font-size:13px;margin-bottom:4px}.needs-clear{padding:12px 0;border-bottom:1px solid var(--line);color:var(--muted);font-size:13px}.lanes{display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:16px;align-items:start}.lane{min-width:0;background:var(--lane-done);border-radius:16px;padding:14px}.lane h3{margin-bottom:12px}.lane .mission{display:block;background:var(--panel);color:var(--ink);border:1px solid var(--line);border-radius:11px;padding:14px;margin-bottom:10px}.lane .mission:last-child{margin-bottom:0}.lane .mission-head{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:8px}.lane .mission-head>.id{grid-column:1;grid-row:1;border:0;padding:0}.lane .mission-title{grid-column:1/3;grid-row:2}.lane .mission-head>time{grid-column:2;grid-row:1}.lane .mission-meta{display:flex;flex-wrap:wrap;margin-top:10px}.lane .mission-summary{flex-basis:100%;white-space:normal;display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;font-size:13px;order:-1;margin-bottom:4px}.lane .avatar{width:29px;height:29px;font-size:11px}.lane-needs:not(.lane-empty){background:var(--needs-solid);color:var(--needs-on)}.lane-needs:not(.lane-empty)>h3{color:var(--needs-on)}.lane-needs.lane-empty>h3{color:var(--muted)}.lane-needs .mission{background:var(--needs-bg);border-color:transparent}.lane-running{background:var(--lane-run)}.lane-running>h3{color:var(--run)}.lane-ready{background:var(--lane-ready)}.lane-ready>h3{color:var(--design)}.lane-done .mission{background:none;border:0;border-bottom:1px solid var(--line);border-radius:0;padding:10px 0;margin:0}.lane-done .mission-title{font-size:14px;font-weight:500}.lane-done .mission-head>.id::before{content:"✓ ";color:var(--run);font-weight:750}.lane-done .chip{display:none}.lane-done .mission-meta:empty{display:none}.lane-done .mission-summary{white-space:nowrap;display:block;overflow:hidden;text-overflow:ellipsis}.lane-done .mission-meta{margin-top:4px}
.agent-tree{padding-left:18px;font-size:12px;color:var(--muted);margin:6px 0}.agent-tree li{padding:3px 0;overflow-wrap:anywhere}.agent-tree ul{padding-left:15px}.agent-done>ul{color:var(--ink)}summary{cursor:pointer;font-size:12px;color:var(--muted);padding:6px 0}.timeline-axis,.timeline-row{display:grid;grid-template-columns:180px minmax(0,1fr);gap:12px}.timeline-axis{font-size:11px;color:var(--muted);padding:12px 0;border-bottom:1px solid var(--line)}.ticks{display:flex;justify-content:space-between}.timeline-row{border-bottom:1px solid var(--line);min-height:44px;align-items:center}.agent-label{display:grid;grid-template-columns:24px minmax(0,1fr);gap:1px 8px;align-items:center;padding:5px 0;min-width:0;font-size:12px;overflow-wrap:anywhere}.agent-label>.avatar{grid-row:1/3}.agent-name{border:0;background:none;padding:0;font-size:12px;text-align:left;min-width:0;font-weight:650}.agent-label>span{grid-column:2}.agent-label span{display:block;font-size:11px;color:var(--muted)}.track{height:38px;position:relative;overflow:hidden;background:repeating-linear-gradient(90deg,transparent 0 calc(25% - 1px),var(--line) calc(25% - 1px) 25%)}.bar{position:absolute;top:15px;height:14px;min-width:5px;padding:0;border:0;border-radius:3px;background:var(--hue)}.bar.working::after{content:"";position:absolute;right:0;top:0;height:100%;width:min(14px,100%);border-radius:0 3px 3px 0;background:repeating-linear-gradient(135deg,var(--hue) 0 3px,var(--panel) 3px 6px)}.mark{position:absolute;top:11px;width:10px;height:10px;transform:translateX(-50%) rotate(45deg);background:var(--hue);border:1px solid var(--panel);pointer-events:none}.mark.report{border-radius:50%;transform:translateX(-50%);width:8px;height:8px;pointer-events:auto}.mark.decision{pointer-events:auto}.mark.ask{border:2px solid var(--needs);background:var(--panel);border-radius:50%;width:17px;height:17px;top:13px}.timeline-legend{font-size:12px;color:var(--muted);margin:10px 0 18px}.empty{color:var(--muted);font-size:13px;padding:10px 0}hr{border:0;border-top:1px solid var(--line);margin:2rem 0}
#dossier{position:fixed;inset:0 0 0 auto;width:min(560px,100%);height:100dvh;max-height:none;max-width:none;margin:0;padding:0;border:0;border-left:1px solid var(--line);background:var(--panel);color:var(--ink);overflow:auto}#dossier::backdrop{background:rgba(0,0,0,.45)}.sheet-top{position:sticky;top:0;display:flex;justify-content:space-between;align-items:center;background:var(--panel);padding:12px 20px;border-bottom:1px solid var(--line);z-index:1}.sheet-body{padding:20px 24px 40px;overflow-wrap:anywhere}.sheet-body h2{font-size:25px;line-height:1.25;margin-bottom:10px}.sheet-body h3{margin:24px 0 10px}.sheet-body p{white-space:pre-wrap}.facts{display:grid;grid-template-columns:80px minmax(0,1fr);gap:8px;font-size:13px}.facts dt{color:var(--muted)}.facts dd{margin:0}.person{padding:10px 0;border-bottom:1px solid var(--line)}.person summary{color:var(--ink);font-size:13px}.person p{font-size:13px}.history{list-style:none;padding:0}.history li{display:grid;grid-template-columns:5rem minmax(0,1fr);gap:6px 12px;padding:12px 0;border-bottom:1px solid var(--line);font-size:13px}.history .entry-text{grid-column:2;white-space:pre-wrap}.history .author{display:block;color:var(--muted);font-size:11px}.history .decision{border-left:3px solid var(--design);padding-left:8px}.doc-list{padding-left:18px;font-size:13px}.doc-list li{padding:6px 0}.sheet-ask{background:var(--needs-bg);border-left:4px solid var(--needs);padding:12px;margin:18px 0}.sheet-ask strong{color:var(--needs)}.sheet-ask p{margin-top:6px}.outcome{padding-top:12px}
@media(max-width:900px){.lanes{grid-template-columns:repeat(2,minmax(0,1fr))}}@media(max-width:480px){header{padding:14px 14px 10px}.app{padding:0 14px 40px}.controls{gap:10px}.seg button{padding:9px 11px}.top h1{font-size:19px}.top label{font-size:13px}.top select{padding:6px}.lanes{grid-template-columns:minmax(0,1fr)}.mission{grid-template-columns:43px minmax(0,1fr) auto;gap:3px 7px}.mission-meta{gap:6px;flex-wrap:wrap}.mission-meta>.mission-summary{flex-basis:100%}.crew-dots{gap:4px}.mission-head>time{font-size:10px}.mission-title{font-size:14px}.timeline-axis,.timeline-row{grid-template-columns:125px minmax(0,1fr);gap:8px}.ticks{font-size:10px}.sheet-body{padding:18px 18px 32px}#dossier{inset:auto 0 0;height:88dvh;border:1px solid var(--line);border-radius:16px 16px 0 0}.history li{grid-template-columns:4.5rem minmax(0,1fr)}}

.avatar-btn,.who{position:relative;display:inline-flex;align-items:center;gap:5px;min-width:0;max-width:100%;border:0;border-radius:99px;padding:0;background:none}
span.avatar{display:inline-grid;place-items:center;line-height:1}.avatar.emoji{font-size:13px;font-weight:400}.lane .avatar.emoji{font-size:16px}
.who{padding:2px 9px 2px 2px;background:var(--track);color:var(--ink)}.who-name{font-size:12px;font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.mission-meta .crew-dots{flex-wrap:wrap;flex-shrink:1;min-width:0;max-width:100%;gap:5px}.who.more{padding:2px 9px;font-size:12px;font-weight:650;color:var(--muted);border:1px solid var(--line)}
.legend{margin-top:12px;font-size:13px;border:1px solid var(--line);border-radius:8px;padding:0 12px;background:var(--panel)}.legend>summary{font-size:13px;font-weight:650;color:var(--ink);padding:9px 0}.legend-grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(150px,1fr));gap:8px 14px;padding:4px 0 10px}.legend-item{display:flex;align-items:center;gap:8px;min-width:0}.legend-item .avatar{width:26px;height:26px}.legend-note{color:var(--muted);font-size:12px;padding-bottom:12px}
.team{display:flex;flex-wrap:wrap;gap:8px}.team-chip{padding:3px 11px 3px 3px;border:2px solid transparent}.team-chip .avatar{width:28px;height:28px;font-size:15px}.team-chip .who-name{font-size:13px}.team-chip.on{border-color:var(--accent);background:var(--panel)}.team-chip .x{font-size:12px;font-weight:750;color:var(--accent);margin-left:2px}
.who.small{padding:1px 7px 1px 1px;gap:4px}.who.small .avatar{width:18px;height:18px;font-size:10px}.who.small .avatar.working::after{width:5px;height:5px;border-width:1px}.who.small .who-name{font-size:11px}
.timeline-head{display:flex;align-items:baseline;gap:8px;flex-wrap:wrap;margin-top:24px}.timeline-head h3{margin:0}.filter-chip{max-width:100%;border:1px solid var(--accent);color:var(--accent);background:var(--panel);border-radius:99px;font-size:12px;padding:3px 9px;overflow-wrap:anywhere;text-align:left}
.history.people li{grid-template-columns:4.5rem minmax(0,1fr)}.entry-body{display:flex;flex-direction:column;gap:4px;min-width:0}.entry-head{display:flex;align-items:center;gap:8px;flex-wrap:wrap;min-width:0}.history.people .entry-text{grid-column:auto}.history.people .decision .entry-body{border-left:3px solid var(--design);padding-left:8px}.history.people li.decision{border-left:0;padding-left:0}.history.people .report .entry-body{border-left:3px solid var(--run);padding-left:8px}.history.people .request .entry-body{border-left:3px solid var(--needs);padding-left:8px}.history.people .note .entry-body{border-left:3px dotted var(--design);padding-left:8px}.history.people .status .entry-body{border-left:3px solid var(--muted);padding-left:8px}.history.people .spawn .entry-body{border-left:3px dashed var(--accent);padding-left:8px}
/* Scope segment: Project ▾ carries the chosen name. */
.seg button.pick{display:inline-flex;align-items:center;gap:5px;max-width:15em}.pick .pname{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;min-width:0}.pick .caret{font-size:11px}
.pick .pdot{width:8px;height:8px;border-radius:50%;background:var(--needs-solid);flex-shrink:0}
.controls{position:relative}
/* Shared picker rows */
.picker-list{list-style:none;margin:0;padding:4px 0;overflow:auto}
.prow{display:grid;grid-template-columns:22px minmax(0,1fr) auto;gap:4px 10px;align-items:center;width:100%;text-align:left;border:0;border-radius:8px;background:none;padding:9px 10px;color:var(--ink)}
.prow:hover,.prow:focus-visible{background:var(--track)}.prow[aria-checked=true]{background:var(--track)}
.prow .check{font-weight:800;color:var(--accent);text-align:center}.prow .pn{font-weight:650;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.prow .counts{display:flex;gap:6px;align-items:center;font-size:12px;color:var(--muted);white-space:nowrap}
.nbadge{font-size:11px;font-weight:750;padding:1px 7px;border-radius:99px;background:var(--needs-solid);color:var(--needs-on)}
.start-tag{grid-column:2;font-size:11px;color:var(--muted);font-weight:500}
.pfilter{display:block;width:100%;font:inherit;padding:8px 10px;border:1px solid var(--line);border-radius:8px;background:var(--bg);color:var(--ink)}
.pfoot{font-size:12px;color:var(--muted);padding:8px 10px 2px;margin:0;border-top:1px solid var(--line)}
.pmatch{padding:10px;color:var(--muted);font-size:13px;margin:0}
/* A + B desktop: popover */
.popover{position:absolute;z-index:60;top:calc(100% + 6px);left:0;width:min(360px,calc(100vw - 28px));max-height:min(70vh,520px);display:flex;flex-direction:column;gap:6px;padding:8px;background:var(--panel);border:1px solid var(--line);border-radius:12px;box-shadow:0 12px 32px rgba(0,0,0,.22)}
.popover h2{font-size:13px;color:var(--muted);margin:2px 10px 0;font-weight:650}

@media(max-width:600px){.popover{position:fixed;top:var(--pop-top,120px)!important;left:14px!important;right:14px;width:auto}}

.empty-state{border:1px dashed var(--line);border-radius:12px;padding:22px 18px;margin:20px 0;background:var(--panel);max-width:640px}
.empty-state h2{margin:0 0 6px}.empty-state p{margin:0 0 14px;color:var(--muted)}.empty-state .acts{display:flex;gap:8px;flex-wrap:wrap}
.empty-state .acts button{padding:8px 14px;border-radius:99px}.empty-state .acts .primary{background:var(--accent);color:var(--panel);border-color:var(--accent);font-weight:650}
#load-state{margin:24px 0;color:var(--muted)}
.loading::before{content:"";display:inline-block;width:.85em;height:.85em;margin-right:.6em;border:2px solid var(--line);border-top-color:var(--muted);border-radius:50%;vertical-align:-.1em;animation:board-spin 1s linear infinite}
@keyframes board-spin{to{transform:rotate(360deg)}}
@media(prefers-reduced-motion:reduce){.loading::before{animation:none}}
</style>
<header><div class="top"><h1>Mission board</h1><label>Theme <select id="theme"><option value="auto">Auto</option><option value="light">Light</option><option value="dark">Dark</option></select></label></div>
<div class="controls"><nav class="seg" aria-label="View mode"><button data-mode="list" aria-pressed="true">List</button><button data-mode="lanes" aria-pressed="false">Lanes</button><button data-mode="timeline" aria-pressed="false">Timeline</button></nav><nav class="seg" aria-label="Project scope"><button id="pick" class="pick" data-view="project" aria-pressed="true" aria-haspopup="dialog" aria-expanded="false" aria-label="Select project"><span class="pdot" hidden></span><span class="pname">Project</span><span class="caret">▾</span></button><button data-view="running" aria-pressed="false">Running</button><button data-view="all" aria-pressed="false">All projects</button></nav><div id="picker"></div></div>
<div class="toggles"><label><input id="all" type="checkbox"> Show earlier completed missions</label><label><input id="done-agents" type="checkbox"> Show done agents</label></div><details class="legend"><summary>What the avatars mean</summary><div id="avatar-legend"></div></details><p id="status" role="status"></p></header>
<div class="app"><p id="load-state" class="loading" role="status">Loading missions...</p><main id="board"></main></div>
<div id="agent-info" class="agent-info" role="status" hidden><p id="agent-identity"></p><button id="close-agent-info">Close agent details</button></div>
<dialog id="dossier" aria-labelledby="dossier-title"><div class="sheet-top"><span id="dossier-label" class="id">Mission dossier</span><button id="close-dossier" autofocus>Close</button></div><div id="dossier-body" class="sheet-body"></div></dialog>
<script>
let view='project', mode='list', refreshing=false, snapshot=null, selection=null, lastOpener=null, agentOpener=null, personFilter=null;
let scopeProject='',startProject='',projectIndex=[],hiddenProjects=0,initialized=false,restoring=false,pickerOpen=false,pickerFilter='',desiredMission=null;
let scopeRevision=0,dossierRevision=0;
const loadState=document.querySelector('#load-state');
const earlierProjects=new Set(), opened=new Set(), board=document.querySelector('#board'), status=document.querySelector('#status'), sheet=document.querySelector('#dossier');
// Snapshot strings are always text, never parsed markup or filesystem URLs.
function node(tag,text,cls){const e=document.createElement(tag);if(text!==undefined)e.textContent=text;if(cls)e.className=cls;return e;}
function stored(key,value){try{if(value===undefined)return localStorage.getItem(key);localStorage.setItem(key,value);}catch(_){}return null;}
function flatten(items){return items.flatMap(a=>[a,...flatten(a.children||[])]);}
function crew(m,p){
 if(Array.isArray(m.crew))return m.crew;
 const people=new Map();
 for(const e of m.entries||[]){const a=people.get(e.author)||{name:e.author,short:e.short_author||e.author,role:agentRole({name:e.author}),kind:'',status:'gone',first:e.time,entries:0};a.first=Math.min(a.first,e.time);a.last=e.time;a.entries++;a.activity=e.text;people.set(e.author,a);}
 for(const a of flatten(p.agents||[]).filter(a=>a.board_mission===m.id)){people.set(a.name,{...people.get(a.name),...a,short:a.short||a.role||a.name,first:people.get(a.name)?.first||m.created,last:people.get(a.name)?.last||m.updated});}
 return [...people.values()];
}
function needs(m,p){return m.needs_you===true||m.status==='needs-decision'||crew(m,p).some(a=>a.status==='needs you');}
function visibleCrew(m,p){return crew(m,p).filter(a=>document.querySelector('#done-agents').checked||a.status!=='done'||a.role==='main');}
function agents(items){
 const ul=node('ul',undefined,'agent-tree'), showDone=document.querySelector('#done-agents').checked;
 function visible(a){return showDone||a.status!=='done'||a.role==='main'||(a.children||[]).some(visible);}
 function append(items,target){let hidden=0;for(const a of items){if(!visible(a)&&!a.keep_done){hidden+=1+append(a.children||[],target);continue;}const li=node('li',`${a.name}${a.helper_limit?` (${a.helpers}/${a.helper_limit} agents)${a.helpers>=a.helper_limit?' full':''}`:''} · ${a.kind} · ${a.model} · ${agentStatus(a)}${a.activity==='-'?'':' · '+a.activity}`,a.status==='done'?'agent-done':'');if(a.children?.length)li.append(agents(a.children));target.append(li);}return hidden;}
 const hidden=append(items,ul);if(hidden)ul.append(node('li',`✓ ${hidden} done`,'meta'));return ul;
}
function relativeTime(epoch,now=Date.now()){const seconds=Math.max(0,Math.floor(now/1000-Number(epoch)));for(const [unit,size] of [['d',86400],['h',3600],['m',60],['s',1]])if(seconds>=size||size===1)return `${Math.floor(seconds/size)}${unit} ago`;}
function timestamp(epoch){const date=new Date(Number(epoch)*1000),e=node('time',Number.isFinite(date.getTime())?relativeTime(epoch):'Unknown time');if(Number.isFinite(date.getTime())){e.dateTime=date.toISOString();e.title=date.toLocaleString();}return e;}
function missionHistory(entries,people){
 if(!entries.length)return node('p','No history yet.','meta');const list=node('ul',undefined,'history people');
 for(const e of entries){const a=people.get(e.author)||{name:e.author,short:e.short_author||e.author,status:'gone'},row=node('li',undefined,e.kind==='progress'?'status':(['spawn','status','report','request','note','decision','done'].includes(e.kind)?e.kind:'')),body=node('div',undefined,'entry-body'),head=node('div',undefined,'entry-head');head.append(agentChip(a,'span','small'),node('span',(e.kind==='done'?'✓ ':'')+e.kind,'meta'));body.append(head,node('span',e.text,'entry-text'));row.append(timestamp(e.time),body);list.append(row);}return list;
}
function fold(key,title,content){const details=node('details');details.open=opened.has(key);details.dataset.fold=key;details.append(node('summary',title),content);details.addEventListener('toggle',()=>{if(details.isConnected){if(details.open)opened.add(key);else opened.delete(key);}});return details;}
function keyFor(p,m){return JSON.stringify([p.project,m.id]);}
function opener(p,m,text,cls){const b=node('button',text,cls);b.dataset.mission=keyFor(p,m);b.addEventListener('click',()=>openDossier(p,m,b));return b;}
function agentRole(a){
 const roles=['main','designer','interface','worker','reviewer','runner','researcher'];
 if(roles.includes(a.role))return a.role;
 const name=String(a.name||'').toLowerCase();
 if(name.endsWith('-main'))return 'main';
 return name.match(/(?:^|[-_])(designer|interface|worker|reviewer|runner|researcher)(?=$|[-_])/)?.[1]||'';
}
const roleEmoji={main:'🧭',designer:'🎨',interface:'💬',worker:'👷',reviewer:'👓',runner:'🏃',researcher:'🔬'};
function agentStatus(a){return a.status==='gone'?'historical':a.status||'unknown';}
function identity(a){return `${a.name} · ${agentRole(a)||'role not recorded'} · ${a.kind||'agent'} · ${agentStatus(a)}`;}
function face(a){const role=agentRole(a),e=node('span',roleEmoji[role]||'❔','avatar emoji '+String(a.status||'').replaceAll(' ','-'));if(role){e.style.setProperty('--role-ink',`var(--role-${role})`);e.style.setProperty('--role-bg',`var(--role-${role}-bg)`);}e.setAttribute('aria-hidden','true');return e;}
function agentChip(a,tag='button',cls=''){
 const b=node(tag,undefined,'who '+cls);b.append(face(a),node('span',a.short||a.name,'who-name'));if(a.helper_limit){const full=a.helpers>=a.helper_limit;b.append(node('span',`(${a.helpers}/${a.helper_limit} agents)${full?' full':''}`,'helper-usage'+(full?' full':'')));}b.title=identity(a);return b;
}
function avatar(a,named=false){
 const b=named?agentChip(a):node('button',undefined,'avatar-btn');if(!named)b.append(face(a));b.dataset.agent=a.name;b.title=identity(a);b.setAttribute('aria-label',b.title);
 b.addEventListener('click',()=>{agentOpener=a.name;document.querySelector('#agent-identity').textContent=b.title;const info=document.querySelector('#agent-info');if(sheet.open)sheet.append(info);else document.body.append(info);info.hidden=false;});return b;
}
function avatarLegend(){
 const roles=node('div',undefined,'legend-grid'),states=node('div',undefined,'legend-grid');
 for(const role of [...Object.keys(roleEmoji),'']){const item=node('span',undefined,'legend-item');item.append(face({role}),node('span',role?role[0].toUpperCase()+role.slice(1):'Role not recorded'));roles.append(item);}
 for(const [state,label] of [['working','Green dot: working now'],['needs you','Red ring: needs you'],['gone','Dashed: done or historical']]){const item=node('span',undefined,'legend-item');item.append(face({role:'worker',status:state}),node('span',label));states.append(item);}
 document.querySelector('#avatar-legend').append(roles,states,node('p','Main is left out of mission rows; it appears in Live agents and in each dossier. Tap a board avatar for its full name. Team chips filter the timeline.','legend-note'));
}
function card(m,p){
 const article=node('article',undefined,'mission'),head=node('div',undefined,'mission-head');article.dataset.status=needs(m,p)?'needs':m.status;head.append(node('span',m.id,'id'),opener(p,m,m.title,'mission-title'),timestamp(m.updated));article.append(head);
 const meta=node('div',undefined,'mission-meta');meta.append(node('span',needs(m,p)?'Needs you':m.status,'chip '+(needs(m,p)?'needs':m.status)));
 const dots=node('span',undefined,'crew-dots');const team=visibleCrew(m,p).filter(a=>agentRole(a)!=='main');for(const a of team.slice(0,3))dots.append(avatar(a,true));if(team.length>3){const more=opener(p,m,`+${team.length-3}`,'who more');more.title=team.slice(3).map(a=>a.short||a.name).join(', ');more.setAttribute('aria-label',`${team.length-3} more: ${more.title}`);dots.append(more);}meta.append(dots);
 const summary=m.status==='done'?m.done:m.latest;if(summary){const latest=node('p',summary,'mission-summary');latest.title=summary;meta.append(latest);}article.append(meta);
 const attached=(p.agents||[]).filter(a=>a.board_mission===m.id);if(attached.length)article.append(fold('agents:'+keyFor(p,m),'Live agents',agents(attached)));
 if(m.status!=='done'&&!m.owner_live&&!m.tagged_live)article.append(node('p',`Owner not shown: ${m.owner}`,'meta'));return article;
}
function doneToday(m){const today=new Date();today.setHours(0,0,0,0);return m.status==='done'&&Number(m.done_time||m.updated)*1000>=today.getTime();}
function selectedMissions(p){return p.missions.filter(m=>m.status!=='done'||document.querySelector('#all').checked||earlierProjects.has(p.project)||doneToday(m));}
function missionList(ms,p){const list=node('div');for(const m of ms.filter(m=>m.status!=='done'))list.append(card(m,p));const today=ms.filter(doneToday);if(today.length){const rows=node('div');for(const m of today)rows.append(card(m,p));const group=fold('done:'+p.project,`Done today · ${today.length}`,rows);group.className='done-fold';list.append(group);}for(const m of ms.filter(m=>m.status==='done'&&!doneToday(m)))list.append(card(m,p));return list;}
function attention(projects){const rows=projects.flatMap(p=>p.missions.filter(m=>needs(m,p)).map(m=>[p,m]));if(!rows.length)return node('div','Needs you · All clear','needs-clear');const block=node('section',undefined,'needs-block');block.append(node('h2',`Needs you · ${rows.length}`));for(const [p,m] of rows){const b=opener(p,m,undefined,'ask-button');b.append(node('span',`${p.project} / ${m.id} · ${m.title}`),node('strong',m.ask||'A decision is needed. Open the dossier for context.'));block.append(b);}return block;}
function timeline(ms,p){
 const box=node('div',undefined,'timeline'),rows=new Map();
 for(const m of ms)for(const a of visibleCrew(m,p)){if(!rows.has(a.name))rows.set(a.name,[]);rows.get(a.name).push({m,a});}
 const now=Date.now()/1000,first=now-3600,span=3600;
 const axis=node('div',undefined,'timeline-axis'),ticks=node('div',undefined,'ticks');const label=t=>new Date(t*1000).toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'});ticks.append(node('span',label(first)),node('span',label(first+span/2)),node('span','Now'));axis.append(node('span','Agents · last hour'),ticks);box.append(axis);
 const percent=t=>Math.max(0,Math.min(100,(t-first)/span*100));
 for(const entries of rows.values()){const row=node('div',undefined,'timeline-row'),a=entries[0].a,b=node('div',undefined,'agent-label');b.append(avatar(a),opener(p,entries[0].m,a.short||a.role||a.name,'agent-name'),node('span',`${entries.map(e=>e.m.id).join(', ')} · ${agentStatus(a)}`));const track=node('div',undefined,'track');track.style.height=`${Math.max(38,entries.length*30)}px`;
  entries.forEach(({m,a},i)=>{const startTime=Number(a.first)||Number(m.created)||now,endTime=a.status==='working'?now:Number(a.last)||Number(a.first)||Number(m.updated)||startTime;if(endTime<first||startTime>now)return;const hue=`var(--h${ms.indexOf(m)%4})`,start=percent(startTime),finish=percent(Math.max(startTime,endTime)),bar=opener(p,m,undefined,'bar '+a.status);bar.style.setProperty('--hue',hue);bar.style.left=`${start}%`;bar.style.width=`${Math.max(0,finish-start)}%`;bar.style.top=`${15+i*30}px`;bar.title=`${m.id} · ${m.title} · ${a.activity||agentStatus(a)}`;bar.setAttribute('aria-label',bar.title);track.append(bar);
   for(const e of m.entries||[])if(e.author===a.name&&(e.kind==='decision'||e.kind==='report')&&e.time>=first&&e.time<=now){const mark=node('span',undefined,'mark '+e.kind);mark.style.left=`${Math.min(97,Math.max(3,percent(e.time)))}%`;mark.style.top=`${(e.kind==='report'?17:11)+i*30}px`;mark.style.setProperty('--hue',hue);mark.title=e.text;track.append(mark);}
   if(needs(m,p)){const mark=node('span',undefined,'mark ask');mark.style.left=`${Math.min(96,Math.max(4,finish))}%`;mark.style.top=`${13+i*30}px`;track.append(mark);}
  });row.append(b,track);box.append(row);
 }
 if(!rows.size)box.append(node('p','No participant activity in this scope.','empty'));box.append(node('p','Last hour · Bars: first to latest activity · Hatched end: working · Diamonds: decisions · Dots: reports · Rings: needs you','timeline-legend'));return box;
}
function render(data){
 const content=document.createDocumentFragment();if(view==='project'&&!data.projects.some(p=>p.missions.length)){content.append(projectEmpty(data.known!==false));board.replaceChildren(content);return;}content.append(attention(data.projects));let first=true;
 for(const p of data.projects){if(!first)content.append(node('hr'));first=false;const section=node('section'),ms=selectedMissions(p),heading=node('div',undefined,'project-head');heading.append(node('h2',p.project),node('span',`${ms.length} missions`,'meta'));section.append(heading);
  if(mode==='lanes'){const lanes=node('div',undefined,'lanes');for(const [id,title,test] of [['needs','Needs you',m=>needs(m,p)],['running','Running',m=>!needs(m,p)&&['active','design'].includes(m.status)],['ready','Ready for you',m=>!needs(m,p)&&['plan-ready','ready-to-push'].includes(m.status)],['done',document.querySelector('#all').checked?'Done':'Done today',m=>!needs(m,p)&&m.status==='done']]){const lane=node('div',undefined,'lane lane-'+id),items=ms.filter(test);if(!items.length)lane.className+=' lane-empty';lane.append(node('h3',`${title} · ${items.length}`));for(const m of items)lane.append(card(m,p));if(!items.length)lane.append(node('p',id==='needs'?'Nothing needs you right now':'Nothing here','empty'));lanes.append(lane);}section.append(lanes);}
  else{if(mode==='timeline')section.append(timeline(ms,p));section.append(missionList(ms,p));}
  const earlier=p.missions.filter(m=>m.status==='done'&&!doneToday(m)).length;if(earlier&&!document.querySelector('#all').checked){const toggle=node('button',`${earlierProjects.has(p.project)?'−':'+'} ${earlier} earlier done`,'earlier-toggle');toggle.addEventListener('click',()=>{if(earlierProjects.has(p.project))earlierProjects.delete(p.project);else earlierProjects.add(p.project);redraw();});section.append(toggle);}if(!p.missions.length)section.append(node('p','No missions in this view.','empty'));
  const unattached=(p.agents||[]).filter(a=>!a.board_mission);if(unattached.length){section.append(node('h3','Live agents'),agents(unattached));}content.append(section);
 }
 if(!data.projects.length)content.append(node('p',data.view==='running'?'Nothing running right now':'No project records yet','empty'));board.replaceChildren(content);
}
function dossierContent(p,m){
 const box=node('div');const title=node('h2',m.title);title.id='dossier-title';box.append(title,node('span',`${p.project} / ${m.id}`,'meta'));
 if(needs(m,p)){const ask=node('div',undefined,'sheet-ask');ask.append(node('strong','Needs you'),node('p',m.ask||'A decision is needed. See the activity below.'));box.append(ask);}
 box.append(node('h3','Goal'),node('p',m.goal||m.title));const facts=node('dl',undefined,'facts');for(const [key,value] of [['Status',m.status],[m.status==='done'?'Outcome':'Latest',m.status==='done'?m.done:m.latest],['Owner',m.owner],['Branch',m.branch],['Worktree',m.worktree]])facts.append(node('dt',key),node('dd',value||'Not recorded'));box.append(node('h3','Facts'),facts);
 const team=[...crew(m,p)].sort((a,b)=>(a.first||0)-(b.first||0)),people=new Map(team.map(a=>[a.name,a])),entries=m.entries||[];
 box.append(node('h3','Team'));const line=node('div',undefined,'team');
 for(const a of team){const on=personFilter===a.name,b=agentChip(a,'button','team-chip'+(on?' on':''));b.dataset.person=a.name;b.setAttribute('aria-pressed',String(on));b.title+=on?' · tap to show everyone':' · tap to show only their timeline';if(on)b.append(node('span','✕','x'));b.addEventListener('click',()=>{personFilter=on?null:a.name;paintDossier(p,m);});line.append(b);}box.append(team.length?line:node('p','No participants recorded.','empty'));
 const head=node('div',undefined,'timeline-head');head.append(node('h3','Timeline'));const who=people.get(personFilter),shown=who?entries.filter(e=>e.author===who.name):entries;
 if(who){const clear=node('button',`Only ${who.short||who.name} · ${shown.length} of ${entries.length} · Clear ✕`,'filter-chip');clear.dataset.clearPerson=who.name;clear.addEventListener('click',()=>{personFilter=null;paintDossier(p,m);});head.append(clear);}box.append(head,missionHistory(shown,people));
 box.append(node('h3','Docs'));const docs=node('ul',undefined,'doc-list');for(const d of m.docs||[]){const li=node('li'),a=node('a',d.summary||d.path||d.report,'code');const params=new URLSearchParams({project:p.project,mission:m.id,view:mode});if(d.report)params.set('report',d.report);else{params.set('path',d.path);params.set('root',d.root||'repo');}a.href='/doc?'+params;li.append(a,node('span',` (${d.source})`,'meta'));docs.append(li);}box.append(docs.children.length?docs:node('p','No docs recorded.','empty'));
 box.append(node('h3','Commits'));const commits=node('ul',undefined,'doc-list');for(const c of m.commits||[]){const li=node('li');li.append(node('span',c.sha+' ','code'),node('span',c.subject));if(c.time)li.append(node('span',' '),timestamp(c.time));commits.append(li);}box.append(commits.children.length?commits:node('p','No commits recorded.','empty'));return box;
}
function rememberFolds(root){for(const e of root.querySelectorAll('details')){if(e.dataset.fold){if(e.open)opened.add(e.dataset.fold);else opened.delete(e.dataset.fold);}}}
function paintDossier(p,m){rememberFolds(sheet);const scroll=sheet.scrollTop,active=document.activeElement,focusKey=active?.parentElement?.dataset?.fold,href=active?.getAttribute?.('href'),person=active?.dataset?.person,clearPerson=active?.dataset?.clearPerson;document.querySelector('#dossier-body').replaceChildren(dossierContent(p,m));document.querySelector('#dossier-label').textContent=`${p.project} / ${m.id}`;if(person||clearPerson){const target=(clearPerson?[...sheet.querySelectorAll('[data-clear-person]')].find(e=>e.dataset.clearPerson===clearPerson):null)||[...sheet.querySelectorAll('[data-person]')].find(e=>e.dataset.person===(person||clearPerson));target?.focus({preventScroll:true});}else if(focusKey){[...sheet.querySelectorAll('details')].find(e=>e.dataset.fold===focusKey)?.querySelector('summary')?.focus({preventScroll:true});}else if(href){[...sheet.querySelectorAll('a')].find(e=>e.getAttribute('href')===href)?.focus({preventScroll:true});}sheet.scrollTop=scroll;}
function openDossier(p,m,button){dossierRevision++;if(selection?.key!==keyFor(p,m))personFilter=null;selection={key:keyFor(p,m),p,m,snapshot};lastOpener=button;paintDossier(p,m);if(!sheet.open)sheet.showModal();sheet.scrollTop=0;desiredMission=[p.project,m.id];commit();}
function clearAgentInfo(){document.querySelector('#agent-info').hidden=true;document.querySelector('#agent-identity').textContent='';}
function pendingDossier(){if(selection)return;document.querySelector('#dossier-body').replaceChildren(node('p','Updating mission dossier...','loading'));}
function redraw(){
 if(!snapshot)return;
 rememberFolds(board);const y=window.scrollY,focused=document.activeElement,mission=focused?.dataset?.mission,agent=focused?.dataset?.agent;
 render(snapshot);clearAgentInfo();
 if(selection){
  for(const p of snapshot.projects){const m=p.missions.find(m=>keyFor(p,m)===selection.key);if(m){selection={...selection,p,m,snapshot};break;}}
  // Keep the visible DOM while out-of-scope history awaits fresh validation.
  if(selection.snapshot===snapshot)paintDossier(selection.p,selection.m);
 }
 if(mission&&!sheet.open){const replacement=[...board.querySelectorAll('[data-mission]')].find(e=>e.dataset.mission===mission);replacement?.focus({preventScroll:true});}
 if(agent){[...(sheet.open?sheet:board).querySelectorAll('[data-agent]')].find(e=>e.dataset.agent===agent)?.focus({preventScroll:true});}
 window.scrollTo(0,y);
}

function stateURL(){const u=new URL(location.href);u.search='';u.searchParams.set('scope',view);if(view==='project')u.searchParams.set('project',scopeProject);u.searchParams.set('mode',mode);if(desiredMission)u.searchParams.set('mission',desiredMission.join('/'));return u;}
function commit(kind='push'){if(restoring||!initialized)return;const u=stateURL();if(u.href!==location.href)window.history[kind==='push'?'pushState':'replaceState'](null,'',u);}
function readURL(){
 const q=new URL(location.href).searchParams,s=q.get('scope');view=['project','running','all'].includes(s)?s:s==='projects'?'all':'project';scopeProject=q.get('project')||startProject;
 if(view==='project'&&!scopeProject&&initialized)view='all';
 const mid=q.get('mission'),slash=mid?.lastIndexOf('/');desiredMission=mid?(slash>=0?[mid.slice(0,slash),mid.slice(slash+1)]:[q.get('project')||scopeProject,mid]):null;
 setMode(q.get('mode')||q.get('view')||stored('board-view'),false);paintScope();
}
function closeDossier(){dossierRevision++;selection=null;desiredMission=null;personFilter=null;if(sheet.open)sheet.close();commit();}
async function restoreDossier(){
 if(!desiredMission){if(sheet.open)sheet.close();selection=null;return;}
 const wanted=desiredMission.join('/'),[project,id]=desiredMission,scope=scopeRevision,revision=dossierRevision;
 let p=snapshot?.projects.find(p=>p.project===project),m=p?.missions.find(m=>m.id===id);
 // A shared dossier may belong to a different scope, or a mission no longer running.
 if(!m){pendingDossier();const response=await fetch('/board.json?'+new URLSearchParams({view:'project',project}),{cache:'no-store'});if(!response.ok)throw new Error('Dossier unavailable');const data=await response.json();p=data.projects.find(p=>p.project===project);m=p?.missions.find(m=>m.id===id);}
 if(wanted!==desiredMission?.join('/')||scope!==scopeRevision||revision!==dossierRevision)return;
 restoring=true;
 if(m){if(!sheet.open)openDossier(p,m,null);else if(selection?.snapshot!==snapshot||selection.p!==p||selection.m!==m){selection={key:keyFor(p,m),p,m,snapshot};paintDossier(p,m);}}
 else{selection=null;desiredMission=null;if(sheet.open)sheet.close();}
 restoring=false;
}
function applyURL(){scopeRevision++;dossierRevision++;clearAgentInfo();restoring=true;closePicker(false);readURL();selection=null;if(sheet.open)sheet.close();restoring=false;refresh();}
function changeScope(next,project=scopeProject){scopeRevision++;clearAgentInfo();closePicker(false);view=next;scopeProject=project;snapshot=null;board.replaceChildren();loadState.hidden=false;loadState.className='loading';loadState.textContent='Loading missions...';status.className='';status.textContent='';paintScope();commit();refresh();}
async function refresh(){
 if(refreshing)return;refreshing=true;const requestedScope=scopeRevision;
 const current=()=>requestedScope===scopeRevision;
 if(!snapshot){loadState.hidden=false;loadState.className='loading';status.textContent='';}
 const slow=setTimeout(()=>{if(current()&&snapshot){status.className='loading';status.textContent='Updating missions...';}},800);
 const params=new URLSearchParams({view:!initialized&&!scopeProject&&view==='project'?'current':view==='all'?'projects':view});if(params.get('view')==='project')params.set('project',scopeProject);
 try{const response=await fetch('/board.json?'+params,{cache:'no-store'});if(!response.ok)throw new Error('Board unavailable');const data=await response.json();if(!current())return;
 startProject=data.start_project||'';projectIndex=data.project_index||[];hiddenProjects=data.projects_without_missions||0;
 const first=!initialized;if(first){initialized=true;restoring=true;readURL();restoring=false;}
 snapshot=data;loadState.hidden=true;paintScope();refreshPicker();redraw();await restoreDossier();if(!current()&&!first)return;if(first)commit('replace');
 status.textContent=data.stale?'Stale since '+new Date(data.snapshot_time*1000).toLocaleTimeString()+' · retrying every 3 seconds':'Updated '+new Date().toLocaleTimeString()+' · refreshes every 3 seconds';}
 catch(error){if(current()){const message=snapshot?'Refresh failed; retrying in 3 seconds.':'Could not load missions; retrying in 3 seconds.';status.textContent=snapshot?message:'';if(!snapshot){loadState.className='';loadState.textContent=message;}}}
 finally{clearTimeout(slow);status.className='';refreshing=false;if(!current())refresh();}
}
function setMode(next,save=true){mode=['list','lanes','timeline'].includes(next)?next:'list';for(const b of document.querySelectorAll('[data-mode]'))b.setAttribute('aria-pressed',String(b.dataset.mode===mode));if(save){stored('board-view',mode);commit();}redraw();}
function paintScope(){
 for(const b of document.querySelectorAll('[data-view]'))b.setAttribute('aria-pressed',String(b.dataset.view===view));
 const btn=document.querySelector('#pick');btn.querySelector('.pname').textContent=view==='project'?scopeProject||'Project':'Project';btn.querySelector('.pdot').hidden=!(view==='project'&&projectIndex.find(p=>p.project===scopeProject)?.needs_you);
 btn.setAttribute('aria-expanded',String(pickerOpen));btn.setAttribute('aria-label',view==='project'?`Project: ${scopeProject}. Select project`:'Select project');
}
function pickable(){return [...projectIndex].sort((a,b)=>b.needs_you-a.needs_you||b.active-a.active||a.project.localeCompare(b.project));}
function positionPicker(){const pop=document.querySelector('#picker').querySelector('.popover');if(!pop)return;const r=document.querySelector('#pick').getBoundingClientRect(),c=document.querySelector('.controls').getBoundingClientRect();document.documentElement.style.setProperty('--pop-top',(r.bottom+6)+'px');pop.style.top=(r.bottom-c.top+6)+'px';pop.style.left=Math.max(0,Math.min(r.left-c.left,c.width-360))+'px';}
function pickerRows(list){
 const ul=node('ul',undefined,'picker-list');ul.setAttribute('role','listbox');ul.setAttribute('aria-label','Projects');
 const shown=list.filter(p=>p.project.toLowerCase().includes(pickerFilter.toLowerCase()));
 for(const p of shown){const li=node('li'),b=node('button',undefined,'prow'),on=view==='project'&&p.project===scopeProject;b.setAttribute('role','option');b.setAttribute('aria-checked',String(on));b.dataset.project=p.project;
 const counts=node('span',undefined,'counts');counts.append(node('span',`${p.active} active`));if(p.needs_you)counts.append(node('span',`${p.needs_you} needs you`,'nbadge'));
 b.append(node('span',on?'✓':'','check'),node('span',p.project,'pn'),counts);if(p.project===startProject)b.append(node('span','Board started here','start-tag'));
 b.addEventListener('click',()=>{changeScope('project',p.project);document.querySelector('#pick').focus({preventScroll:true});});li.append(b);ul.append(li);}
 return shown.length?ul:node('p',`No project matches “${pickerFilter}”`,'pmatch');
}
function refreshPicker(){
 if(!pickerOpen)return;
 const pop=document.querySelector('#picker').querySelector('.popover');if(!pop)return;
 const body=pop.querySelector('.pbody'),footer=pop.querySelector('.pfoot'),focused=document.activeElement?.dataset?.project,scroll=body.scrollTop;
 let filter=pop.querySelector('.pfilter');
 // Keep an existing input even if the list shrinks, preserving text and caret.
 if(!filter&&projectIndex.length>8){filter=node('input',undefined,'pfilter');filter.type='search';filter.placeholder='Filter projects';filter.setAttribute('aria-label','Filter projects');filter.addEventListener('input',()=>{pickerFilter=filter.value;refreshPicker();});pop.querySelector('.psearch').append(filter);}
 pop.querySelector('.psearch').hidden=!filter;
 body.replaceChildren(pickerRows(pickable()));footer.textContent=hiddenProjects?`${hiddenProjects} project${hiddenProjects===1?'':'s'} without missions not listed`:'';footer.hidden=!hiddenProjects;
 if(focused){([...pop.querySelectorAll('.prow')].find(e=>e.dataset.project===focused)||filter||pop.querySelector('.prow')||document.querySelector('#pick')).focus({preventScroll:true});}
 body.scrollTop=scroll;positionPicker();
}
function openPicker(){
 pickerOpen=true;pickerFilter='';paintScope();const host=document.querySelector('#picker'),pop=node('div',undefined,'popover'),body=node('div',undefined,'pbody');body.style.cssText='overflow:auto;min-height:0';pop.setAttribute('role','dialog');pop.setAttribute('aria-label','Select project');pop.append(node('h2','Select project'),node('div',undefined,'psearch'),body,node('p',undefined,'pfoot'));
 host.replaceChildren(pop);refreshPicker();(pop.querySelector('.pfilter')||pop.querySelector('[aria-checked=true]')||pop.querySelector('.prow'))?.focus({preventScroll:true});
}
function closePicker(refocus=true){if(!pickerOpen)return;pickerOpen=false;document.querySelector('#picker').replaceChildren();paintScope();if(refocus)document.querySelector('#pick').focus({preventScroll:true});}
function projectEmpty(known){const box=node('section',undefined,'empty-state');box.append(node('h2',known?`No missions in ${scopeProject} yet`:`No project named ${scopeProject}`),node('p',known?'Missions show up here once an agent in this project runs “tmux-agents mission add”.':'It may have been renamed, or this link came from another machine.'));const acts=node('div',undefined,'acts');for(const [label,action] of [['Select project',openPicker],['Running',()=>changeScope('running')],['All projects',()=>changeScope('all')]]){const b=node('button',label,label==='Select project'?'primary':'');b.addEventListener('click',e=>{e.stopPropagation();action();});acts.append(b);}box.append(acts);return box;}
const scheme=matchMedia('(prefers-color-scheme: dark)'),theme=document.querySelector('#theme');
function applyTheme(){document.documentElement.dataset.theme=theme.value==='auto'?(scheme.matches?'dark':'light'):theme.value;}
theme.value=['auto','light','dark'].includes(stored('board-theme'))?stored('board-theme'):'auto';applyTheme();theme.addEventListener('change',()=>{stored('board-theme',theme.value);applyTheme();});scheme.addEventListener('change',applyTheme);
for(const button of document.querySelectorAll('[data-mode]'))button.addEventListener('click',()=>setMode(button.dataset.mode));
for(const button of document.querySelectorAll('[data-view]'))button.addEventListener('click',()=>{if(button.dataset.view==='project'){if(pickerOpen)closePicker();else openPicker();}else changeScope(button.dataset.view);});
document.querySelector('#all').addEventListener('change',redraw);
document.querySelector('#done-agents').addEventListener('change',redraw);
document.querySelector('#close-agent-info').addEventListener('click',()=>{document.querySelector('#agent-info').hidden=true;[...(sheet.open?sheet:board).querySelectorAll('[data-agent]')].find(e=>e.dataset.agent===agentOpener)?.focus({preventScroll:true});});
document.querySelector('#close-dossier').addEventListener('click',closeDossier);
sheet.addEventListener('cancel',e=>{e.preventDefault();closeDossier();});
sheet.addEventListener('click',e=>{if(e.target===sheet){const r=sheet.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)closeDossier();}});
sheet.addEventListener('close',()=>{if(sheet.open)return;document.querySelector('#agent-info').hidden=true;const key=lastOpener?.dataset.mission;[...board.querySelectorAll('[data-mission]')].find(e=>e.dataset.mission===key)?.focus({preventScroll:true});});
document.addEventListener('keydown',e=>{if(e.key==='Escape'&&pickerOpen){e.preventDefault();closePicker();}if(pickerOpen&&['ArrowDown','ArrowUp'].includes(e.key)){const rows=[...document.querySelector('#picker').querySelectorAll('.prow')],i=rows.indexOf(document.activeElement),n=rows[(i+(e.key==='ArrowDown'?1:-1)+rows.length)%rows.length];if(n){e.preventDefault();n.focus();}}});
document.addEventListener('click',e=>{if(pickerOpen&&!e.target.closest('#picker,#pick'))closePicker(false);});
window.addEventListener('resize',positionPicker);window.addEventListener('scroll',positionPicker);
window.addEventListener('popstate',applyURL);
avatarLegend();readURL();refresh();setInterval(refresh,3000);
</script></html>'''


# Document access is deliberately narrower than a file server: each request
# rechecks the mission's current registration and the resolved filesystem root.
DOC_LIMIT = 512 * 1024


def read_text_file(path):
    descriptor = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    with os.fdopen(descriptor, 'rb') as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size > DOC_LIMIT:
            raise ValueError('not a regular file')
        data = stream.read(DOC_LIMIT + 1)
    if len(data) > DOC_LIMIT:
        raise ValueError('document too large')
    return data.decode('utf-8')


class DocumentUnavailable(ValueError):
    """A safe, user-facing reason without filesystem exception details."""


def registered_document(project, mission, query):
    docs = mission.get('docs', [])
    if query.get('report'):
        report = query['report'][0]
        registered = [d for d in docs if d.get('report') == report
                      and float(d.get('expires', 0)) > time.time()]
        if not re.fullmatch(r'[rm][0-9a-f]{12}', report) or len(registered) != 1:
            raise DocumentUnavailable('This report is not registered or has expired')
        state = Path(os.environ.get('XDG_STATE_HOME', str(Path.home() / '.local/state'))) / 'tmux-agents'
        matches = [p for p in state.glob(f'*/messages/{report}.txt')
                   if p.is_file() and not p.is_symlink()
                   and p.stat().st_mtime + 604800 > time.time()]
        if len(matches) != 1:
            raise DocumentUnavailable('This report is unavailable')
        return registered[0].get('summary') or report, read_text_file(matches[0]), registered[0]
    path = query.get('path', [''])[0]
    root_name = query.get('root', ['repo'])[0]
    registered = [d for d in docs if d.get('path') == path and d.get('root', 'repo') == root_name]
    if len(registered) != 1 or root_name not in ('repo', 'worktree'):
        raise DocumentUnavailable(f"This document is not registered for {mission['id']}")
    repo = project.get('repo', '')
    if not repo or not Path(repo).is_absolute():
        raise DocumentUnavailable('No repository is recorded')
    root = Path(repo)
    if root_name == 'worktree':
        worktree = mission.get('worktree', '')
        if not worktree:
            raise DocumentUnavailable(f"{mission['id']} has no worktree recorded")
        root = root / worktree
    # Check containment before existence: errors must never expose outside paths.
    root = root.resolve()
    candidate = (root / (Path(path).expanduser() if path.startswith('~/') else path)).resolve()
    try:
        relative = candidate.relative_to(root)
    except ValueError:
        raise DocumentUnavailable('This document is outside its registered root') from None
    if candidate.suffix.lower() != '.md':
        raise DocumentUnavailable('Not a Markdown file')
    if not candidate.is_file():
        raise DocumentUnavailable(f'File not found at {relative} (root: {root_name})')
    try:
        content = read_text_file(candidate)
    except (OSError, ValueError):
        raise DocumentUnavailable('This document could not be read (requires a regular UTF-8 Markdown file within the size limit)') from None
    return path, content, registered[0]


def document_url(project, mission, doc, view='list'):
    values = {'project': project['project'], 'mission': mission['id'], 'view': view}
    if 'report' in doc:
        values['report'] = doc['report']
    else:
        values.update(path=doc['path'], root=doc.get('root', 'repo'))
    return '/doc?' + urlencode(values)


def markdown(text, link):
    """Small, escaped Markdown subset; no embedded HTML or image fetching."""
    def inline(value, depth=0):
        value = html.escape(value, quote=True)
        if depth > 8:
            return value
        pattern = r'(`+)(.+?)\1|\[([^\]\n]+)\]\(([^\s)]+)\)|(\*\*|__)(.+?)\5|(?<!\w)(\*|_)([^\n]+?)\7(?!\w)'
        def token(match):
            if match[1]:
                return '<code>' + match[2] + '</code>'
            if match[3] is not None:
                target = link(html.unescape(match[4]))
                label = inline(html.unescape(match[3]), depth + 1)
                return '<a href="' + html.escape(target, quote=True) + '">' + label + '</a>' if target else label
            tag, content = ('strong', match[6]) if match[5] else ('em', match[8])
            return '<' + tag + '>' + inline(html.unescape(content), depth + 1) + '</' + tag + '>'
        return re.sub(pattern, token, value)

    def blocks(lines, depth=0):
        if depth > 32:
            return '<p>' + html.escape('\n'.join(lines)) + '</p>'
        result, i = [], 0
        while i < len(lines):
            line = lines[i]
            if not line.strip():
                i += 1
                continue
            fence = re.match(r'^\s*(`{3,}|~{3,})(.*)$', line)
            if fence:
                body = []
                i += 1
                while i < len(lines) and not re.fullmatch(r'\s*' + re.escape(fence[1][0]) + '{' + str(len(fence[1])) + r',}\s*', lines[i]):
                    body.append(lines[i]); i += 1
                result.append('<pre><code>' + html.escape('\n'.join(body)) + '</code></pre>')
                i += 1
                continue
            heading = re.match(r'^(#{1,6})\s+(.+)', line)
            if heading:
                level = str(len(heading[1]))
                slug = re.sub(r'[^\w -]', '', heading[2].lower()).replace(' ', '-')
                result.append(f'<h{level} id="{html.escape(slug, quote=True)}">{inline(heading[2])}</h{level}>')
                i += 1
                continue
            if re.match(r'^\s*>', line):
                quote = []
                while i < len(lines) and re.match(r'^\s*>', lines[i]):
                    quote.append(re.sub(r'^\s*> ?', '', lines[i])); i += 1
                result.append('<blockquote>' + blocks(quote, depth + 1) + '</blockquote>')
                continue
            item = re.match(r'^(\s*)([-+*]|\d+[.)])\s+(.+)', line)
            if item:
                indent = len(item[1]); ordered = item[2][0].isdigit(); entries = []
                while i < len(lines):
                    current = re.match(r'^(\s*)([-+*]|\d+[.)])\s+(.+)', lines[i])
                    if not current or len(current[1]) != indent or current[2][0].isdigit() != ordered:
                        break
                    body = [current[3]]; i += 1
                    while i < len(lines) and (not lines[i].strip() or len(lines[i])-len(lines[i].lstrip()) > indent):
                        if lines[i].strip():
                            body.append(lines[i][min(len(current[0])-len(current[3]), len(lines[i])-len(lines[i].lstrip())):])
                        else:
                            body.append('')
                        i += 1
                    entries.append('<li>' + blocks(body, depth + 1) + '</li>')
                tag = 'ol' if ordered else 'ul'
                result.append('<' + tag + '>' + ''.join(entries) + '</' + tag + '>')
                continue
            if i + 1 < len(lines) and '|' in line and re.fullmatch(r'\s*\|?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)+\|?\s*', lines[i+1]):
                cells = lambda row: row.strip().strip('|').split('|')
                head = '<tr>' + ''.join('<th>' + inline(c.strip()) + '</th>' for c in cells(line)) + '</tr>'
                i += 2; rows = []
                while i < len(lines) and '|' in lines[i] and lines[i].strip():
                    rows.append('<tr>' + ''.join('<td>' + inline(c.strip()) + '</td>' for c in cells(lines[i])) + '</tr>'); i += 1
                result.append('<div class="table-scroll"><table><thead>' + head + '</thead><tbody>' + ''.join(rows) + '</tbody></table></div>')
                continue
            paragraph = [line]; i += 1
            while i < len(lines) and lines[i].strip() and not re.match(r'^\s*(#{1,6}\s|>|[-+*]\s|\d+[.)]\s|`{3,}|~{3,})', lines[i]):
                if i + 1 < len(lines) and '|' in lines[i] and re.match(r'^\s*\|?\s*:?-+', lines[i+1]):
                    break
                paragraph.append(lines[i]); i += 1
            result.append('<p>' + inline('\n'.join(paragraph)) + '</p>')
        return ''.join(result)
    return blocks(text.expandtabs(4).splitlines())


def document_page(project, mission, doc, title, text, view, reason=None):
    def link(target):
        url = urlsplit(target)
        if url.scheme in ('http', 'https') and url.netloc:
            return target
        if target.startswith('#'):
            return target
        if url.scheme or url.netloc or url.query or not url.path.lower().endswith('.md'):
            return None
        path = posixpath.normpath(posixpath.join(posixpath.dirname(doc.get('path', '')), unquote(url.path)))
        matches = [d for d in mission.get('docs', []) if d.get('path') == path and d.get('root', 'repo') == doc.get('root', 'repo')]
        if len(matches) == 1:
            return document_url(project, mission, matches[0], view) + ('#' + url.fragment if url.fragment else '')
        return None
    style = PAGE.split('<style>', 1)[1].split('</style>', 1)[0]
    back = '/?' + urlencode({'scope': 'project', 'project': project['project'], 'mode': view, 'mission': project['project'] + '/' + mission['id']})
    return ('<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">'
            '<title>' + html.escape(title) + '</title><style>' + style + '''
.doc{max-width:820px;margin:auto;padding:24px 20px 60px;overflow-wrap:anywhere}.doc h1,.doc h2,.doc h3,.doc h4{margin:24px 0 12px}.doc p,.doc ul,.doc ol,.doc pre,.doc blockquote{margin:12px 0}.doc li p{margin:4px 0}.doc a{color:var(--accent)}.doc pre{padding:14px;background:var(--track);white-space:pre-wrap;overflow-wrap:anywhere}.doc code{font-size:.9em}.doc blockquote{border-left:3px solid var(--line);padding-left:16px}.table-scroll{overflow-x:auto}table{border-collapse:collapse;width:100%}th,td{border:1px solid var(--line);padding:8px;text-align:left}
</style><header><div class="top"><a href="''' + html.escape(back, quote=True) + '''">Back to mission dossier</a><label>Theme <select id="theme"><option value="auto">Auto</option><option value="light">Light</option><option value="dark">Dark</option></select></label></div></header><main class="doc">'''
            + '<p class="meta">' + html.escape(project['project'] + ' / ' + mission['id'] + ' / ' + title) + '</p>'
            + ('<h1>Document unavailable</h1><p>' + html.escape(reason) + '</p>' if reason is not None else markdown(text, link)) + '''</main><script>
const theme=document.querySelector('#theme'),scheme=matchMedia('(prefers-color-scheme: dark)');
try{theme.value=localStorage.getItem('board-theme')||'auto';}catch(_){}
function apply(){document.documentElement.dataset.theme=theme.value==='auto'?(scheme.matches?'dark':'light'):theme.value;}
theme.addEventListener('change',()=>{try{localStorage.setItem('board-theme',theme.value);}catch(_){}apply();});scheme.addEventListener('change',apply);apply();
</script></html>''')


def mission_needs(mission, project):
    def flatten(agents):
        for agent in agents:
            yield agent
            yield from flatten(agent.get('children', []))
    crew = mission.get('crew')
    if not isinstance(crew, list):
        crew = [a for a in flatten(project.get('agents', []))
                if a.get('board_mission') == mission.get('id')]
    return (mission.get('needs_you') is True or mission.get('status') == 'needs-decision'
            or any(a.get('status') == 'needs you' for a in crew))


class SnapshotUnavailable(Exception):
    pass


class SnapshotCache:
    """Single-flight snapshots: concurrent requests share one CLI run, and a
    slow or failed refresh serves the last good snapshot marked stale."""

    def __init__(self, command, ttl, wait, start_ttl=None, timeout=60, hard_wait=30):
        self.command, self.ttl, self.wait, self.timeout, self.hard_wait = command, ttl, wait, timeout, hard_wait
        self.start_ttl = ttl * 20 if start_ttl is None else start_ttl
        self.lock = threading.Lock()
        self.entries = {}

    def _run(self, flags):
        result = subprocess.run([str(self.command), '--json', *flags],
                                capture_output=True, check=True, timeout=self.timeout)
        return json.loads(result.stdout)

    def _refresh(self, entry, flags, done):
        try:
            value = self._run(flags)
            with self.lock:
                entry['value'], entry['mono'], entry['wall'] = value, time.monotonic(), time.time()
        except (subprocess.SubprocessError, OSError, ValueError):
            pass
        finally:
            with self.lock:
                entry['flight'] = None
            done.set()

    def _kick(self, flags, ttl):
        with self.lock:
            entry = self.entries.setdefault(flags, dict(value=None, mono=0, wall=0, flight=None))
            now = time.monotonic()
            if entry['value'] is not None and now - entry['mono'] < ttl:
                return entry, None, now
            if entry['flight'] is None:
                flight = threading.Event()
                entry['flight'] = flight
                try:
                    threading.Thread(target=self._refresh, args=(entry, flags, flight), daemon=True).start()
                except RuntimeError:
                    entry['flight'] = None
                    return entry, None, now
            return entry, entry['flight'], now

    def get_many(self, wanted):
        """wanted: [(flags, ttl, optional)] -> ([values], oldest snapshot time, stale).

        An optional snapshot is never waited on once cached and never makes the
        result stale or older."""
        started = [(self._kick(flags, ttl), optional) for flags, ttl, *rest in wanted
                   for optional in [bool(rest and rest[0])]]
        quick = time.monotonic() + self.wait
        deadline = time.monotonic() + self.hard_wait
        values, times, stale = [], [], False
        for (entry, flight, now), optional in started:
            if flight is not None:
                with self.lock:
                    cached = entry['value'] is not None
                if not (optional and cached and self.start_ttl > 0):
                    flight.wait(max(0, (quick if cached else deadline) - time.monotonic()))
            with self.lock:
                value, mono, wall = entry['value'], entry['mono'], entry['wall']
            if value is None:
                raise SnapshotUnavailable()
            values.append(value)
            if not optional:
                stale = stale or (flight is not None and mono < now)
                times.append(wall)
        return values, min(times, default=time.time()), stale


def env_seconds(name, default):
    try:
        value = float(os.environ.get(name, default))
    except ValueError:
        return default
    return value if value >= 0 else default


def make_handler(board_command):
    ttl = env_seconds('TMUX_AGENTS_BOARD_CACHE_SECS', 3.0)
    wait = env_seconds('TMUX_AGENTS_BOARD_WAIT_SECS', 2.0)
    cache = SnapshotCache(board_command, ttl, wait)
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
            elif url.path == '/doc':
                query = parse_qs(url.query)
                view = query.get('view', ['list'])[0]
                if view not in ('list', 'lanes', 'timeline'):
                    view = 'list'
                project = {'project': query.get('project', [''])[0]}
                mission = {'id': query.get('mission', [''])[0]}
                try:
                    projects = cache.get_many([(('--projects',), cache.ttl, False)])[0][0]['projects']
                    matches = [(p, m) for p in projects for m in p['missions']
                               if m['id'] == query.get('mission', [''])[0]
                               and (not query.get('project') or p['project'] == query['project'][0])]
                    if len(matches) != 1:
                        raise DocumentUnavailable('This mission is missing or ambiguous')
                    project, mission = matches[0]
                    title, content, doc = registered_document(project, mission, query)
                    page = document_page(project, mission, doc, title, content, view)
                except (SnapshotUnavailable, subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError) as error:
                    reason = str(error) if isinstance(error, DocumentUnavailable) else 'This document is unavailable'
                    page = document_page(project, mission, {}, 'Document unavailable', '', view, reason=reason)
                    self.respond(404, page.encode(), 'text/html; charset=utf-8')
                    return
                self.respond(200, page.encode(), 'text/html; charset=utf-8')
            elif url.path == '/board.json':
                query = parse_qs(url.query, keep_blank_values=True)
                view = query.get('view', ['current'])[0]
                name = query.get('project', [''])[0]
                if view not in ('current', 'running', 'projects', 'project'):
                    self.respond(400, b'{"error":"invalid view"}', 'application/json')
                    return
                if view == 'project' and (not name or len(name) > 200 or
                                          any(ord(c) < 32 or 127 <= ord(c) <= 159 for c in name)):
                    self.respond(400, b'{"error":"invalid project"}', 'application/json')
                    return
                try:
                    wanted = [(('--projects',), ttl), ((), cache.start_ttl, True)]
                    if view == 'running':
                        wanted.append((('--running',), ttl))
                    values, taken, stale = cache.get_many(wanted)
                    projects, current = values[0], values[1]
                    data = dict(projects) if view != 'running' else dict(values[2])
                    if view == 'current':
                        names = [p['project'] for p in current['projects']][:1]
                        boards = [p for p in projects['projects'] if p['project'] in names]
                        # Only existing mission directories appear in --projects;
                        # a start project without one keeps its own current board.
                        data = dict(projects, view='current', projects=boards or current['projects'][:1])
                    data['snapshot_time'] = int(taken)
                    data['stale'] = stale
                    data['start_project'] = next((p['project'] for p in current['projects']), '')
                    data['project_index'] = [dict(project=p['project'],
                        active=sum(m.get('status') != 'done' for m in p['missions']),
                        needs_you=sum(mission_needs(m, p) for m in p['missions']))
                        for p in projects['projects'] if p['missions']]
                    data['projects_without_missions'] = sum(not p['missions'] for p in projects['projects'])
                    if view == 'project':
                        data['view'] = view
                        data['projects'] = [p for p in projects['projects'] if p['project'] == name]
                        data['known'] = bool(data['projects'])
                except (SnapshotUnavailable, subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError):
                    self.respond(503, b'{"error":"board snapshot unavailable"}', 'application/json')
                    return
                self.respond(200, json.dumps(data).encode(), 'application/json; charset=utf-8')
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

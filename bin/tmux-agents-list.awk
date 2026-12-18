# One pane snapshot and one record batch; all graph walks stay in memory.
BEGIN { FS = "\t"; OFS = "\t"; prefix = ENVIRON["LIST_PREFIX"] "-"; now = ENVIRON["LIST_NOW"] + 0; for (i=1;i<256;i++) byte[sprintf("%c",i)]=i }
# Preview activity is the final field and can contain tabs or multiple lines.
# Handle the whole preview stream before interpreting list protocol tags.
ENVIRON["LIST_PREVIEW"]=="1" {
    if (NR==1) {
        preview_name=$2; preview_start=$3; work=$4; preview_last=$5; preview_turns=$6
        if (numeric(work) && numeric($7) && $8=="working" && $9=="" && $10=="" && $11!=1) work+=now>$7 ? now-$7 : 0
        preview_tracked=($12==1)
        if (!preview_tracked) work=""
        preview_activity=$13
        for (i=14;i<=NF;i++) preview_activity=preview_activity " " $i
    } else preview_activity=preview_activity "\n" $0
    next
}
# Chip rows use the same live graph, before membership/attention filtering.
ENVIRON["LIST_CHIP"]=="1" {
    p=$1
    if (p in name) next
    order[++np]=p; chiprow[p]=$0
    name[p]=$2; dead[p]=$3; state[p]=$4; session[p]=$5; perm[p]=$6
    activity[p]=$7; parent[p]=$8; attention[p]=$9; waiting[p]=$10
    ismember[p]=($11==1); tracked[p]=($12==1); isshell[p]=($13==1); startup[p]=($14==1)
    next
}
$1 == "P" {
    p = $2
    if (p in name) next
    order[++np] = p
    name[p]=$3; dead[p]=$4; perm[p]=$5; state[p]=$6; parent[p]=$7
    session[p]=$8; activity[p]=$9; path[p]=$10; location[p]=$11
    # P16..21 are timing; P22 is membership; P23 is explicit hook tracking.
    # P24..25 identify persistent shells and their independent origin window.
    isshell[p]=($24==1); shellwindow[p]=$25
    command_id[p]=$26; command_text[p]=$27; command_status[p]=$28; startup[p]=($29==1)
    if ($26!="" && $26!="-") livecommand[$26]=p
    attention[p]=$12; waiting[p]=$13; window[p]=$14; ismember[p]=($22==1); tracked[p]=($23==1)
    if ($15 != "-") byid[$15]=p
    state_since[p]=$16; worked[p]=$17; last_turn[p]=$18; turns[p]=$19; turn_start[p]=$20; started[p]=$21
    next
}
# R9..14 are saved timing; R15 is membership; R16 marks top-level launchers.
$1 == "R" { record[$2]=1; rid[$2]=$3; closed[$2]=$4; owner[$2]=$5; dir[$2]=$6; label[$2]=$7; parentlabel[$2]=$8; saved_since[$2]=$9; saved_worked[$2]=$10; saved_last[$2]=$11; saved_turns[$2]=$12; saved_start[$2]=$14; recordmember[$2]=($15==1); launcher[$2]=($16==1); next }
$1 == "C" { commands[$2]=1; commandpane[$2]=$3; commandcreated[$2]=$4; commandowner[$2]=$5; commanddir[$2]=$6; commandname[$2]=$7; commandparent[$2]=$8; commandwindow[$2]=$9; commandtext[$2]=$10; commandstatus[$2]=$11; next }
$1 == "D" { project[$2]=$3; next }
# Propagate each working node up through nonworking ancestors. Stopping at
# another working node produces the nearest working descendants in pane order.
# Only the current snapshot participates; stale/dead/shell rows cannot wait.
function live_waits( i, child, ancestor, visited) {
    for (i=1;i<=np;i++) {
        child=order[i]
        if (dead[child]==1 || isshell[child] || name[child]=="-" || !tracked[child] || state[child]!="working") continue
        ancestor=parent[child]; visited="|" child "|"
        while ((ancestor in name) && !index(visited,"|" ancestor "|")) {
            if (dead[ancestor]==1 || isshell[ancestor] || state[ancestor]=="working") break
            visited=visited "|" ancestor "|"
            livewaiting[ancestor]=livewaiting[ancestor] (livewaiting[ancestor]!="" ? ", " : "") name[child]
            ancestor=parent[ancestor]
        }
    }
}
function waiting_report(p, report) {
    if (livewaiting[p]=="") return report
    if (report=="" || report=="-") report=state[p]=="needs_you" ? "needs you" : state[p]
    return report " · waiting on " livewaiting[p]
}
# Walk to the first visible live ancestor, with the original pane as fallback.
function visible(p, original, visited) {
    original=p
    while ((p in name) && !index(visited, "|" p "|")) {
        visited=visited "|" p "|"
        if (index(session[p], prefix) != 1) return p
        p=parent[p]
    }
    return original
}
function record_window(n, visited) {
    while (n != "" && !index(visited, "|" n "|")) {
        visited=visited "|" n "|"
        if (n in byid) return window[visible(byid[n])]
        n=owner[n]
    }
    return ""
}
function owner_label(n, p) {
    p=owner[n]
    if (p in byid) return name[byid[p]]
    if (label[p]!="") return label[p]
    return parentlabel[n]!="" ? parentlabel[n] : "-"
}
# Decode UTF-8 explicitly under LC_ALL=C, so BSD awk and byte-oriented awk
# agree. Combining marks occupy no cells; East Asian wide/emoji occupy two.
function charwidth(cp) {
    if (cp<32 || (cp>=127 && cp<160) || (cp>=768 && cp<=879) ||
        (cp>=6832 && cp<=6911) || (cp>=7616 && cp<=7679) ||
        (cp>=8203 && cp<=8207) || (cp>=8234 && cp<=8238) ||
        (cp>=8294 && cp<=8297) || (cp>=8400 && cp<=8447) ||
        (cp>=65024 && cp<=65039) || (cp>=65056 && cp<=65071) ||
        (cp>=917760 && cp<=917999)) return 0
    return (cp>=4352 && (cp<=4447 || cp==8986 || cp==8987 || cp==9001 || cp==9002 ||
        (cp>=9193 && cp<=9196) || cp==9200 || cp==9203 ||
        (cp>=9725 && cp<=9726) || (cp>=9748 && cp<=9749) ||
        (cp>=9800 && cp<=9811) || cp==9855 || cp==9875 || cp==9889 ||
        (cp>=9898 && cp<=9899) || (cp>=9917 && cp<=9918) ||
        (cp>=9924 && cp<=9925) || cp==9934 || cp==9940 || cp==9962 ||
        (cp>=9970 && cp<=9971) || cp==9973 || cp==9978 || cp==9981 ||
        cp==9989 || (cp>=9994 && cp<=9995) || cp==10024 || cp==10060 ||
        cp==10062 || (cp>=10067 && cp<=10069) || cp==10071 ||
        (cp>=10133 && cp<=10135) || cp==10160 || cp==10175 ||
        (cp>=11035 && cp<=11036) || cp==11088 || cp==11093 ||
        (cp>=11904 && cp<=42191 && cp!=12351) ||
        (cp>=44032 && cp<=55203) || (cp>=63744 && cp<=64255) ||
        (cp>=65040 && cp<=65049) || (cp>=65072 && cp<=65135) ||
        (cp>=65281 && cp<=65376) || (cp>=65504 && cp<=65510) ||
        (cp>=127744 && cp<=129791) || (cp>=131072 && cp<=262141))) ? 2 : 1
}
function decode(s, at, b, cp, j) {
    b=byte[substr(s,at,1)]; bytes=1; cp=b
    if (b>=240) { bytes=4; cp=b-240 }
    else if (b>=224) { bytes=3; cp=b-224 }
    else if (b>=192) { bytes=2; cp=b-192 }
    for (j=1;j<bytes;j++) cp=cp*64+byte[substr(s,at+j,1)]-128
    return charwidth(cp)
}
function cells(s, at, total) {
    for (at=1;at<=length(s);at+=bytes) total+=decode(s,at)
    return total+0
}
function head(s, limit, at, used, w, out) {
    for (at=1;at<=length(s);at+=bytes) {
        w=decode(s,at); if (used+w>limit) break
        out=out substr(s,at,bytes); used+=w
    }
    return out
}
function tail(s, limit, at, total, skip, w, out) {
    total=cells(s); skip=total-limit
    for (at=1;at<=length(s);at+=bytes) {
        w=decode(s,at)
        if (skip<=0) out=out substr(s,at,bytes)
        skip-=w
    }
    return out
}
function fit(s, limit) { return cells(s)<=limit ? s : head(s,limit-1) "…" }
function compact(s) { return cells(s)<=26 ? s : head(s,11) "…" tail(s,14) }
function padded(s, width) { return s sprintf("%*s",width-cells(s),"") }
function localname(s, proj, kind, prefix) {
    kind=s; sub(/-.*/,"",kind); prefix=kind "-" proj "-"
    return index(s,prefix)==1 ? kind "·" substr(s,length(prefix)+1) : s
}
function numeric(n) { return n ~ /^[0-9]+$/ }
function elapsed(n) {
    if (n<0) n=0
    return n<60 ? int(n) "s" : (n<3600 ? int(n/60) "m" : (n<86400 ? int(n/3600) "h" : int(n/86400) "d"))
}
function duration(n, a, b) {
    if (n<0) n=0
    if (n<60) return int(n) "s"
    if (n<3600) return int(n/60) "m"
    if (n<86400) { a=int(n/3600) "h"; b=int(n%3600/60); return a (b ? b "m" : "") }
    a=int(n/86400) "d"; b=int(n%86400/3600); return a (b ? b "h" : "")
}
function timecell(since, work) {
    return (numeric(since) ? elapsed(now-since) : "") (numeric(work) ? (numeric(since) ? " · " : "") "worked " duration(work) : "")
}
function wrapped(s, width, at, used, w, ch, out) {
    gsub(/\r/, "", s); gsub(/\t/, " ", s)
    for (at=1;at<=length(s);at+=bytes) {
        w=decode(s,at); ch=substr(s,at,bytes)
        if (ch=="\n") { out=out ch; used=0; continue }
        if (used+w>width && used>0) { out=out "\n"; used=0 }
        out=out ch; used+=w
    }
    return out
}
# fzf ~7 pins a fixed name/activity/timing/separator header. Keep exactly
# three activity lines even for older records with no activity.
function preview_lines(s, width, lines, n, j, out) {
    n=split(wrapped(s,width),lines,"\n")
    for (j=1;j<=3;j++) {
        if (j>1) out=out "\n"
        out=out (j==3 && n>3 ? head(lines[j],width-1) "…" : lines[j])
    }
    return out
}
function metadata(full, start, work, last, count) {
    return full "\n" preview_lines(preview_activity,preview_width) "\nstarted " (numeric(start) ? start : "?") " · age " (numeric(start) ? elapsed(now-start) : "?") "\n" (preview_tracked ? "worked " (numeric(work) ? duration(work) : "?") " · last turn " (numeric(last) ? duration(last) : "?") " · turns " (numeric(count) ? count : "?") : "tracking -")
}
function add(rank, section, id, label, status, ownername, report, timing) {
    nr++; ranks[nr]=rank; sections[nr]=section; ids[nr]=id; labels[nr]=label
    statuses[nr]=status; parents[nr]=ownername; reports[nr]=report
    timings[nr]=timing
    widths[nr]=cells(status)
    if (widths[nr]>statuswidth) statuswidth=widths[nr]
    if (cells(timing)>statuswidth) statuswidth=cells(timing)
    if (!(section in best) || rank<best[section]) best[section]=rank
}
function before(a,b) {
    if (best[sections[a]] != best[sections[b]]) return best[sections[a]] < best[sections[b]]
    if (sections[a] != sections[b]) return "x" sections[a] < "x" sections[b]
    if (ranks[a] != ranks[b]) return ranks[a] < ranks[b]
    # Preserve snapshot order (and alphabetical record order) for equal ranks.
    return a < b
}
function color(s) {
    if (s=="⚠ permission") return "\033[1;97;41m" s "\033[0m"
    if (s=="◆ needs you" || s=="✉ message waiting") return "\033[1;30;48;5;214m" s "\033[0m"
    if (s=="⠿ working") return "\033[38;5;117m" s "\033[0m"
    if (s=="○ idle" || s=="↺ closed") return "\033[38;5;244m" s "\033[0m"
    if (s=="✓ done") return "\033[38;5;114m" s "\033[0m"
    return "\033[38;5;240m" s "\033[0m"
}
# Only startup permission waits bypass the ordinary top-level filter.
function global_attention(p) {
    return tracked[p] && (state[p]=="needs_you" || (startup[p] && perm[p]!="-"))
}
function live_status(p, status) {
    if (command_id[p]!="" && command_id[p]!="-") { rank=3; status=command_status[p] }
    else if (dead[p]==1) { rank=5; status="✗ exited" }
    else if (perm[p]!="-") { rank=0; status="⚠ permission" }
    else if (waiting[p]!="-") { rank=1; status="✉ message waiting" }
    else if (isshell[p]) { rank=3; status="shell" }
    else if (!tracked[p]) { rank=3; status="-" }
    else if (state[p]=="needs_you") { rank=1; status="◆ needs you" }
    else if (state[p]=="idle") { rank=3; status="○ idle" }
    else if (state[p]=="done") { rank=4; status="✓ done" }
    else { rank=2; status="⠿ working" }
    return status
}
END {
    if (ENVIRON["BOARD_HINT"]!="") {
        board_width=ENVIRON["BOARD_COLUMNS"]+0
        if (board_width<2) board_width=80
        board_wrap("",ENVIRON["BOARD_HINT"],"2")
        exit
    }
    if (ENVIRON["LIST_PREVIEW"]=="1") {
        preview_width=ENVIRON["FZF_PREVIEW_COLUMNS"]
        if (!numeric(preview_width) || preview_width<2) preview_width=40
        print metadata(preview_name,preview_start,work,preview_last,preview_turns)
        printf "\033[2m"
        for (i=0;i<preview_width;i++) printf "─"
        printf "\033[0m\n"
        exit
    }
    if (ENVIRON["LIST_BOARD"]=="1") { board_render(); exit }
    live_waits()
    if (ENVIRON["LIST_CHIP"]=="1") {
        for (i=1;i<=np;i++) {
            p=order[i]
            if (((parent[p]!="-" && name[p]!="-") || (name[p]!="-" && dead[p]!=1 && global_attention(p)) || waiting[p]!="-") &&
                (!ismember[p] || (dead[p]!=1 && (perm[p]!="-" || (tracked[p] && state[p]=="needs_you") || waiting[p]!="-"))))
                print chiprow[p], (livewaiting[p]!="" ? livewaiting[p] : "-")
        }
        exit
    }
    target=ENVIRON["LIST_WINDOW"]
    if (target=="") target=window[ENVIRON["TMUX_PANE"]]
    scope=ENVIRON["LIST_SCOPE"]; mode=ENVIRON["LIST_MODE"]
    namewidth=26; statuswidth=6
    for (p in name) if (target!="" && (window[p]==target || (isshell[p] && (parent[p]=="-" || !(parent[p] in name)) && shellwindow[p]==target))) inwindow[p]=1
    do {
        changed=0
        for (p in name) if (!inwindow[p] && inwindow[parent[p]]) { inwindow[p]=1; changed=1 }
    } while (changed)
    for (i=1;i<=np;i++) {
        p=order[i]
        if (!((name[p]!="-" && (mode=="all" || parent[p]!="-" || isshell[p] || (dead[p]!=1 && global_attention(p)))) || waiting[p]!="-")) continue
        status=live_status(p)
        section=index(session[p],prefix)==1 ? substr(session[p],length(prefix)+1) : project[path[p]]
        rowproject=section
        report=(command_id[p]!="" && command_id[p]!="-" ? command_text[p] : activity[p])
        if (status=="✓ done" && report!="" && report!="-") report="done · " report
        report=waiting_report(p,report)
        if (dead[p]!=1 && (waiting[p]!="-" || (parent[p]!="-" && perm[p]!="-") || global_attention(p))) {
            since=perm[p]!="-" ? perm[p] : (waiting[p]!="-" ? waiting[p] : attention[p])
            if (since !~ /^[0-9]+$/) since=now
            rank=since-20000000000
            if (report=="-") report="no report yet"
            report=location[visible(p)] " · " section " · " report
            section="needs you"
        } else {
            if (mode!="all" && ismember[p] && index(session[p],prefix)!=1) continue
            if (scope!="all" && !inwindow[p]) continue
        }
        ownername=(parent[p] in name) && name[parent[p]]!="-" ? name[parent[p]] : "-"
        work=worked[p]
        if (numeric(work) && numeric(turn_start[p]) && state[p]=="working" && perm[p]=="-" && waiting[p]=="-" && dead[p]!=1)
            work+=now>turn_start[p] ? now-turn_start[p] : 0
        since=state_since[p]
        if (perm[p]!="-") since=perm[p]
        else if (waiting[p]!="-") since=waiting[p]
        else if (state[p]=="needs_you" && !numeric(since)) since=attention[p]
        if (!tracked[p]) {
            work=""
            if (perm[p]=="-" && waiting[p]=="-") since=""
        }
        add(rank,section,p,name[p]=="-" ? p : name[p],status,ownername,report,timecell(since,work))
        pp=parent[p]
        parentprojects[nr]=index(session[pp],prefix)==1 ? substr(session[pp],length(prefix)+1) : project[path[pp]]
        rowmembers[nr]=ismember[p]
        rowprojects[nr]=rowproject
    }
    # Shell glob order used to be the stable tie-break for closed records.
    for (n in record) if (!launcher[n] && rid[n]!="" && !(n in byid) && (scope=="all" || (target!="" && record_window(owner[n])==target))) {
        j=++nc
        while (j>1 && "x" names[j-1]>"x" n) { names[j]=names[j-1]; j-- }
        names[j]=n
    }
    for (i=1;i<=nc;i++) {
        n=names[i]
        add(20000000000-closed[n],"closed (" nc ") · enter reopens","closed:" n,label[n],"↺ closed",owner_label(n),project[dir[n]],timecell(closed[n],saved_worked[n]))
        rowmembers[nr]=recordmember[n]
        rowprojects[nr]=project[dir[n]]
    }
    for (n in commands) if (!(n in livecommand)) {
        cw=record_window(commandowner[n]); if (cw=="") cw=commandwindow[n]
        if (scope!="all" && (target=="" || cw!=target)) continue
        cp=commandowner[n]
        ownername=(cp in byid) ? name[byid[cp]] : commandparent[n]
        if (ownername=="") ownername="-"
        add(6,"commands","command:" n,commandname[n],commandstatus[n],ownername,commandtext[n],timecell(commandcreated[n],""))
        rowprojects[nr]=project[commanddir[n]]
    }
    # Small in-memory stable sort replaces sort/cut/column processes.
    for (i=1;i<=nr;i++) {
        j=i
        while(j>1 && before(i,sorted[j-1])) { sorted[j]=sorted[j-1]; j-- }
        sorted[j]=i
    }
    fields=ENVIRON["TMUX_AGENTS_LIST_FIELDS"]=="1"
    if (fields) printf "ID\037\037"; else printf "ID "
    printf "%-*s  %-*s  PARENT%s%c",namewidth,"NAME",statuswidth,"STATUS",(nr==0 && scope!="all" ? " (ctrl-t: all windows)" : ""),30
    for (i=1;i<=nr;i++) {
        r=sorted[i]; section=sections[r]; report=reports[r]
        if (report=="" || report=="-") report="no report yet"
        display=labels[r]; ownerdisplay=parents[r]
        if (section==rowprojects[r]) {
            display=localname(display,rowprojects[r])
            if (parentprojects[r]==rowprojects[r]) ownerdisplay=localname(ownerdisplay,rowprojects[r])
        }
        display=compact(display); ownerdisplay=(rowmembers[r] ? "member of " : "") compact(ownerdisplay)
        if (fields) printf "%s \037%s\037",ids[r],labels[r]
        else printf "%s ",ids[r]
        if (section!=last) { printf "\033[1;38;5;180m▸ %s\033[0m\n",section; last=section }
        if (fields) printf "\037"
        printf "%s",padded(display,namewidth)
        if (fields) printf "\037"
        printf "  %s%*s  %s\n  \033[38;5;245m%s  %s  ",color(statuses[r]),statuswidth-widths[r],"",ownerdisplay,padded(fit(report,namewidth-2),namewidth-2),padded(timings[r],statuswidth)
        if (fields) printf "\037"
        printf "%s",rowprojects[r]
        if (fields) printf "\037"
        printf "\033[0m"
        printf "%c",30
    }
}

# Board records are generated from the same snapshot and saved session args.
$1=="B" { board_project=$2; board_width=$3+0; board_missing=$4; next }
$1=="M" { missions[++nm]=$2; mission_title[nm]=$3; mission_owner[nm]=$4; mission_status[nm]=$5; mission_update[nm]=$6; mission_latest[nm]=$8; mission_done[nm]=$9; mission_done_time[nm]=$10+0; mission_history_count[nm]=$11+0; mission_history_open[nm]=$12+0; mission_live[nm]=$13+0; mission_goal[nm]=$14; mission_filtered[nm]=$15+0; next }
$1=="G" { board_placement[$2,$3]=1; next }
$1=="H" { board_helpers[$2]=$3; board_limit[$2]=$4; next }
$1=="F" { board_keep[$2]=1; next }
$1=="T" { board_root[$2]=$3; next }
$1=="L" {
    i=++log_count[$2]; line=$0
    if (numeric($3) && NF>=6) {
        log_time[$2,i]=$3; log_kind[$2,i]=$5
        sub(/^L\t[^\t]*\t[^\t]*\t[^\t]*\t[^\t]*\t/,"",line)
    } else sub(/^L\t[^\t]*\t/,"",line)
    gsub(/\t/,"  ",line); mission_log[$2,i]=line; next
}
$1=="A" { board_kind[$2]=$3; board_model[$2]=$4; board_project_of[$2]=$5; board_role[$2]=$6; next }
# Accumulate plain segments, fit once, then decorate the surviving bytes.
function board_segment(s, style) {
    gsub(/[[:cntrl:]]/," ",s)
    board_parts[++board_count]=s; board_styles[board_count]=style
    board_text=board_text s
}
function board_flush( fitted, remaining, j, part, style, out, clipped) {
    fitted=fit(board_text,board_width); clipped=(fitted!=board_text)
    remaining=length(fitted)-(clipped ? length("…") : 0)
    for (j=1;j<=board_count && remaining>0;j++) {
        part=substr(board_parts[j],1,remaining); remaining-=length(part)
        style=board_styles[j]
        if (ENVIRON["BOARD_COLOR"]=="1") {
            if (style=="spin" && ENVIRON["BOARD_SPIN"]=="1") part="\001"
            if (style=="spin") style="38;5;117"
            if (style!="") part="\033[" style "m" part "\033[0m"
        }
        out=out part
    }
    print out (clipped ? "…" : "")
    board_count=0; board_text=""
}
function board_line(s, style) { board_segment(s,style); board_flush() }
# Wrap whole UTF-8 characters using the same cell widths as row fitting.
function board_wrap(prefix, text, style, indent, part, room) {
    indent=cells(prefix)
    # On very narrow panes put metadata above the text rather than starving it.
    if (indent>board_width-2) {
        board_wrap("",prefix,style)
        prefix=""; indent=0
    }
    do {
        room=board_width-cells(prefix)
        part=head(text,room)
        board_line(prefix part,style)
        text=substr(text,length(part)+1)
        prefix=sprintf("%*s",indent,"")
    } while (text!="")
}
function board_tree(p, depth, visited, unassigned, pinned_tree, j, child, short, status, glyph, style, kindprefix, nameproject, hidden, show) {
    if (index(visited,"|" p "|" ) || assigned[p]) return
    visited=visited "|" p "|"; assigned[p]=1
    show=board_keep[p] || ENVIRON["BOARD_SHOW_DONE"]=="1"
    if (show) {
        short=board_short[name[p]]
        status=live_status(p)
        if (ENVIRON["BOARD_VIEW"]=="running" && perm[p]=="-" && waiting[p]=="-" && state[p]!~/^(working|needs_you|idle|done)$/) status="-"
        style=color(status); sub(/^\033\[/,"",style); sub(/m.*/,"",style)
        glyph=status=="-" ? "·" : substr(status,1,index(status," ")-1)
        sub(/^[^ ]+ /,"",status)
        board_segment(sprintf("%*s",depth*2+2,""))
        board_segment(glyph,status=="working" ? "spin" : style)
        board_segment(" " short)
        if (p in board_limit) board_segment(" (" board_helpers[p] "/" board_limit[p] " agents)" (board_helpers[p]>=board_limit[p] ? " full" : ""),board_helpers[p]>=board_limit[p] ? "1" : "")
        board_segment("  ")
        board_segment(board_kind[p] " · " board_model[p],"38;5;245")
        if (status!="working") { board_segment("  "); board_segment(status,style) }
        if (activity[p]!="-" && activity[p]!="") board_segment("  " activity[p],"38;5;245")
        board_flush()
    }
    for (j=1;j<=np;j++) {
        child=board_order[j]
        if (!board_live(child) || parent[child]!=p || (unassigned && !board_in_project(child))) continue
        # Each mission root is rendered separately, never inside its parent tree.
        if (board_root[child]!="") continue
        hidden+=board_tree(child,depth+1,visited,unassigned,pinned_tree)
    }
    if (!show) return hidden+1
    board_done_summary(hidden,depth+1)
    return 0
}
function board_done_summary(count, depth) {
    if (count) board_line(sprintf("%*s",depth*2+2,"") "✓ " count " done","2")
}
function board_live(p) { return name[p]!="-" && name[p]!="" && dead[p]!=1 && !isshell[p] }
# Ownership keeps project descendants visible when their cwd changes.
function board_in_project(p, seen) {
    while (board_live(p) && !index(seen,"|" p "|")) {
        if (board_project_of[p]==board_project || board_placement[p,board_project]) return 1
        seen=seen "|" p "|"; p=parent[p]
    }
    return 0
}
# Names are shortened against the mission project, even after a child changes cwd.
function board_register(n, projectname, short) {
    if (n in board_short) return
    projectname=board_project=="home" ? "~" : board_project
    short=n
    sub(/^[^-]+-/,"",short)
    if (index(short,projectname "-")==1) short=substr(short,length(projectname)+2)
    else short=n
    board_short[n]=short; board_short_count[short]++
}
function board_displayed(m) { return mission_status[m]!="done" || expanded[m] || ENVIRON["BOARD_ALL"]=="1" }
function board_render( m,j,p,root,k,status,style,n,donecount,folded,ids,t,prefix,seen,hidden,mission_hidden) {
    # Stable insertion sort uses the shared list rank without changing pane order.
    for (j=1;j<=np;j++) {
        p=order[j]; status=live_status(p); board_rank[p]=rank; k=j
        while (k>1 && board_rank[board_order[k-1]]>board_rank[p]) { board_order[k]=board_order[k-1]; k-- }
        board_order[k]=p
        if (board_live(p)) board_register(name[p])
    }
    # Preserve non-done nodes and their ancestors, including cycles safely.
    for (j=1;j<=np;j++) {
        p=order[j]
        if (!board_live(p) || (live_status(p)=="✓ done" && board_role[p]!="main")) continue
        seen=""
        while (board_live(p) && !index(seen,"|" p "|")) {
            board_keep[p]=1; seen=seen "|" p "|"
            if (board_root[p]!="") break
            p=parent[p]
        }
    }
    for (m=1;m<=nm;m++) {
        board_register(mission_owner[m])
        if (mission_status[m]=="done") {
            k=++donecount; t=mission_done_time[m] ? mission_done_time[m] : mission_update[m]+0
            while (k>1 && done_time[k-1]<t) { done_order[k]=done_order[k-1]; done_time[k]=done_time[k-1]; k-- }
            done_order[k]=m; done_time[k]=t
        }
    }
    for (n in board_short) if (board_short_count[board_short[n]]>1) board_short[n]=n
    for (j=1;j<=donecount && j<=3;j++) expanded[done_order[j]]=1
    if (board_width<2) board_width=80
    board_line("Mission board · " board_project,"1")
    for (j=1;j<=np;j++) {
        p=board_order[j]
        if (board_live(p) && board_in_project(p) && board_role[p]=="main" && board_root[p]=="") {
            if (!pinned++) { board_line(""); board_line("▸ pinned","1;38;5;180") }
            board_tree(p,0,"",1,1)
        }
    }
    if (board_missing==1) board_line("No mission records (M<N>.mission)")
    for (m=1;m<=nm;m++) {
        status=mission_status[m]
        if (!board_displayed(m)) {
            folded++; ids=ids (ids=="" ? "" : ", ") missions[m]; continue
        }
        board_line("")
        style=status=="active" ? "38;5;117" : status=="needs-decision" ? "1;30;48;5;214" : status=="ready-to-push" ? "38;5;114" : status=="done" ? "38;5;240" : "38;5;245"
        if (ENVIRON["BOARD_PICKER"]=="1") board_segment(ENVIRON["BOARD_SELECTED"]==board_project "/" missions[m] ? "> " : "  ","1;38;5;117")
        if (ENVIRON["BOARD_PICKER"]=="1" && mission_history_count[m]) board_segment(mission_history_open[m] ? "▾ " : "▸ ","38;5;245")
        board_segment(missions[m],"1"); board_segment("  " mission_title[m] "  ")
        board_segment(status,style); board_segment(" · ")
        board_segment(elapsed(now-mission_update[m]) " ago","38;5;240"); board_flush()
        if (mission_goal[m]!="") board_line("  " mission_goal[m],"38;5;245")
        if (status=="done") {
            if (mission_done[m]!="") board_line("  ✓ " mission_done[m],"38;5;240")
        } else if (!mission_live[m] && mission_filtered[m]) {
            if (mission_latest[m]!="") board_line("  last: " mission_latest[m],"38;5;245")
        } else if (!mission_live[m]) {
            board_line("  ⚠ owner gone (" board_short[mission_owner[m]] ")" (mission_latest[m]!="" ? " · last: " mission_latest[m] : ""),"1;30;48;5;214")
        }
        if (mission_history_open[m] && !mission_history_count[m]) board_line("  no history yet","38;5;245")
        for (j=1;j<=log_count[missions[m]];j++) {
            prefix="  " (numeric(log_time[missions[m],j]) ? elapsed(now-log_time[missions[m],j]) " ago · " log_kind[missions[m],j] " · " : "")
            if (mission_history_open[m]) board_wrap(prefix,mission_log[missions[m],j],"38;5;245")
            else board_line(prefix mission_log[missions[m],j],"38;5;245")
        }
        mission_hidden=0
        for (j=1;j<=np;j++) { p=board_order[j]; if (board_live(p) && board_root[p]==missions[m]) mission_hidden+=board_tree(p,0,"") }
        board_done_summary(mission_hidden,0)
    }
    if (folded) { board_line(""); board_line("… " folded " earlier done: " ids,"38;5;240") }
    for (j=1;j<=np;j++) { p=board_order[j]; if (board_live(p) && board_in_project(p) && !assigned[p]) { board_line(""); board_line("▸ unassigned","1;38;5;180"); break } }
    # Roots first, then any remaining cyclic/orphan graph components.
    for (j=1;j<=np;j++) { p=board_order[j]; if (board_live(p) && board_in_project(p) && !assigned[p] && !(board_in_project(parent[p]))) hidden+=board_tree(p,0,"",1) }
    for (j=1;j<=np;j++) { p=board_order[j]; if (board_live(p) && board_in_project(p) && !assigned[p]) hidden+=board_tree(p,0,"",1) }
    board_done_summary(hidden,0)
}

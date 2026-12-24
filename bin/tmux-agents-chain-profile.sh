#!/usr/bin/env bash
# Named selections are immutable data; source after lib.sh.

_chain_profile_error() { printf 'chain profile: %s\n' "$*" >&2; return 1; }

# Validate bytes before bash reads them, preserving explicit empty final fields.
_chain_profile_rows() {
  perl -e '
    use strict; use warnings; local $/; my $s=<STDIN> // "";
    die "chain profile: control byte in definition\n" if $s =~ /[\x00-\x08\x0b-\x1f\x7f]/;
    my @roles=qw(main designer interface worker reviewer runner researcher);
    my @lines=split /\n/,$s,-1; pop @lines if @lines && $lines[-1] eq "";
    die "chain profile: expected seven canonical rows\n" unless @lines==7;
    my @out;
    for my $i (0..6) {
      my @r=split /\t/,$lines[$i],-1;
      die "chain profile: invalid $roles[$i] row\n" unless @r==3 && $r[0] eq $roles[$i] && length $r[1] && $r[1] !~ /\s/;
      $r[2]="" if $r[2] eq "none";
      push @out,join("\t",@r);
    }
    print join("\n",@out),"\n";
  '
}

chain_profile_validate_rows() {
  local rows line role rest agent codex_homes
  rows="$(_chain_profile_rows)" || return 1
  if [ -n "${TMUX:-}" ]; then require_tmux; else
    local _TMUX_SETTINGS_LOADED=1
    local _TMUX_SETTING_KEYS=() _TMUX_SETTING_VALUES=()
  fi
  if [ "$#" -gt 0 ]; then codex_homes="$1"; else resolve_codex_homes codex_homes; fi
  while IFS= read -r line; do
    role="${line%%$'\t'*}"; rest="${line#*$'\t'}"; agent="${rest%%$'\t'*}"
    name_kind_for "$agent" >/dev/null || { _chain_profile_error "unknown $role agent '$agent'"; return 1; }
  done <<< "$rows"
}

chain_profile_apply_overrides() {
  local role key agent args source override codex_homes
  codex_homes="${chain_profile_codex_homes:-}"
  for role in "${CHAIN_ROLES[@]}"; do
    key="chain_${role}_override"; override="${!key:-}"
    [ -n "$override" ] || continue
    agent="chain_$role"; args="chain_${role}_args"; source="chain_${role}_source"
    name_kind_for "$override" >/dev/null || { _chain_profile_error "unknown $role agent '$override'"; return 1; }
    if [ "$override" != "${!agent}" ]; then
      printf 'chain profile: %s override changes agent; clearing role args\n' "$role" >&2
      printf -v "$args" %s ''
    fi
    printf -v "$agent" %s "$override"
    printf -v "$source" %s explicit
  done
}

_chain_profile_encode() {
  local role agent args source
  {
    printf '%s\n%s\n%s\n' "$chain_profile_name" "$chain_profile_revision" "$chain_profile_codex_homes"
    for role in "${CHAIN_ROLES[@]}"; do
      agent="chain_$role"; args="chain_${role}_args"; source="chain_${role}_source"
      printf '%s\t%s\t%s\t%s\n' "$role" "${!agent}" "${!args}" "${!source}"
    done
  } | perl -MJSON::PP -MMIME::Base64 -e '
    use strict; use warnings; chomp(my @s=<STDIN>);
    my ($name,$revision,$homes)=splice @s,0,3;
    print encode_base64(encode_json({version=>1,name=>$name,revision=>$revision,codex_homes=>$homes,rows=>[map {[split /\t/,$_,-1]} @s]}),"");
  '
}

chain_profile_decode() {
  local decoded line role rest agent args source n=0
  chain_profile_blob='' chain_profile_name='' chain_profile_revision='' chain_profile_codex_homes=''
  decoded="$(perl -MJSON::PP -MMIME::Base64 -e '
    use strict; use warnings;
    my $b=$ARGV[0]; die "chain profile: invalid active encoding\n" unless $b =~ /\A[A-Za-z0-9+\/]+={0,2}\z/;
    my $p=eval {decode_json(decode_base64($b))};
    sub scalar_text {defined($_[0]) && !ref($_[0]) && $_[0] !~ /[\x00-\x1f\x7f]/}
    die "chain profile: invalid active snapshot\n" unless ref($p) eq "HASH" && ($p->{version}//0)==1 && scalar_text($p->{name}) && $p->{name}=~/\A[A-Za-z0-9][A-Za-z0-9._-]*\z/ && scalar_text($p->{revision}) && length($p->{revision}) && scalar_text($p->{codex_homes}) && ref($p->{rows}) eq "ARRAY" && @{$p->{rows}}==7;
    my @roles=qw(main designer interface worker reviewer runner researcher);
    for my $i (0..6) {
      my $r=$p->{rows}[$i];
      die "chain profile: invalid $roles[$i] snapshot row\n" unless ref($r) eq "ARRAY" && @$r==4 && !grep {!scalar_text($_)} @$r;
      die "chain profile: invalid $roles[$i] snapshot values\n" unless $r->[0] eq $roles[$i] && length($r->[1]) && $r->[1] !~ /\s/ && ($r->[3] eq "explicit" || $r->[3] eq "profile:$p->{name}");
    }
    print "$p->{name}\n$p->{revision}\n$p->{codex_homes}\n";
    print join("\t",@$_),"\n" for @{$p->{rows}};
  ' "$1")" || return 1
  while IFS= read -r line; do
    n=$((n+1))
    case "$n" in 1) chain_profile_name="$line"; continue ;; 2) chain_profile_revision="$line"; continue ;; 3) chain_profile_codex_homes="$line"; continue ;; esac
    role="${line%%$'\t'*}"; rest="${line#*$'\t'}"
    agent="${rest%%$'\t'*}"; rest="${rest#*$'\t'}"
    args="${rest%%$'\t'*}"; source="${rest#*$'\t'}"
    printf -v "chain_$role" %s "$agent"
    printf -v "chain_${role}_args" %s "$args"
    printf -v "chain_${role}_source" %s "$source"
  done <<< "$decoded"
  chain_profile_blob="$1"
}

chain_profile_select() {
  local selection rows line role rest agent args codex_homes
  chain_profile_blob='' chain_profile_name='' chain_profile_revision='' chain_profile_codex_homes=''
  if [ -n "${TMUX:-}" ]; then require_tmux; else
    local _TMUX_SETTINGS_LOADED=1
    local _TMUX_SETTING_KEYS=() _TMUX_SETTING_VALUES=()
  fi
  selection="$(python3 -S "${BASH_SOURCE[0]%/*}/tmux_agents_config.py" profile select "$@")" || return 1
  [ -n "$selection" ] || return 0
  chain_profile_name="${selection%%$'\n'*}"; rows="${selection#*$'\n'}"
  resolve_codex_homes codex_homes
  printf '%s\n' "$rows" | chain_profile_validate_rows "$codex_homes" || return 1
  chain_profile_codex_homes="$codex_homes"
  while IFS= read -r line; do
    role="${line%%$'\t'*}"; rest="${line#*$'\t'}"; agent="${rest%%$'\t'*}"; args="${rest#*$'\t'}"
    [ "$args" != none ] || args=''
    printf -v "chain_$role" %s "$agent"
    printf -v "chain_${role}_args" %s "$args"
    printf -v "chain_${role}_source" %s "profile:$chain_profile_name"
  done <<< "$rows"
  chain_profile_apply_overrides || return 1
  chain_profile_revision="$(perl -e 'open(my $fh,"<","/dev/urandom") or die "$!"; read($fh,my $bytes,16)==16 or die "short random read"; print unpack("H*",$bytes)')" || return 1
  chain_profile_blob="$(_chain_profile_encode)" || return 1
  chain_profile_decode "$chain_profile_blob"
}

# Interactive fzf choice among saved profiles. Sets chain_pick_name; empty when
# the picker does not apply. The UI uses /dev/tty; stdout stays untouched.
# $1=force: also pick when a saved default exists (--pick).
chain_profile_pick() {
  chain_pick_name=''
  local script="${BASH_SOURCE[0]%/*}/tmux-agents-chain-profile" names default rows name summary index=0 start=1 choice rc
  [ -t 0 ] && [ -t 1 ] || return 0
  command -v fzf >/dev/null 2>&1 || return 0
  names="$("$script" list 2>/dev/null)" || return 0
  [ "$(printf '%s\n' "$names" | grep -c .)" -gt 1 ] || return 0
  default="$("$script" default 2>/dev/null || true)"
  [ "${1:-}" = force ] || [ -z "$default" ] || return 0
  rows=''
  while IFS= read -r name; do
    [ -n "$name" ] || continue
    index=$((index+1))
    summary="$("$script" show "$name" 2>/dev/null | perl -F'\t' -lane '
      my ($r,$a,$g)=@F; my $m=($g//"")=~/--model\s+(\S+)/ ? " $1" : "";
      push @o,"$r $a$m"; END { print join " · ",@o }')" || summary=''
    [ "$name" != "$default" ] || { start="$index"; summary="(default) $summary"; }
    rows="$rows$name"$'\t'"$summary"$'\n'
  done <<< "$names"
  rc=0
  choice="$(printf '%s' "$rows" | fzf --delimiter=$'\t' --with-nth=1,2 --no-multi \
    --prompt='chain profile> ' --header='Enter: start chain with this profile, Esc: cancel' \
    --bind "load:pos($start)" \
    --preview "\"$script\" show {1} | column -t -s \"\$(printf '\\t')\"" --preview-window=right,60%,wrap)" || rc=$?
  case "$rc" in
    0) ;;
    1|130) printf 'start chain: cancelled, nothing created\n' >&2; return 1 ;;
    *) printf 'start chain: fzf failed (exit %s), nothing created\n' "$rc" >&2; return 1 ;;
  esac
  chain_pick_name="${choice%%$'\t'*}"
  [ -n "$chain_pick_name" ] || { printf 'start chain: no profile chosen\n' >&2; return 1; }
}

# One pane snapshot and one bulk record read, also reused by status. The first
# fourteen pane fields deliberately match status orientation fields.
chain_profile_snapshot() {
  chain_profile_panes="$(tmux list-panes -a -F '#{pane_id}	#{@agent}	#{@role}	#{@parent}	#{pane_current_command}	#{@state}	#{@state_since}	#{@perm_since}	#{@msg_waiting_since}	#{pane_dead}	#{@tracked}	#{@shell}	#{@peers}	#{@agent_id}')" || return 1
  chain_profile_read_records
}
chain_profile_read_records() {
  local dir
  dir="$(sessions_dir)"
  # Only live identities can establish chain membership or appear in status.
  # Stream pane IDs to one bulk reader; neither history nor filenames enter argv.
  chain_profile_records="$(printf '%s\n' "$chain_profile_panes" | perl -e '
    use strict; use warnings; my $dir=$ARGV[0]; my %seen;
    while (<STDIN>) {
      chomp; my @f=split /\t/,$_,-1; my $id=$f[13]//"";
      next unless $id =~ /^a[0-9a-f]{12}$/ && !$seen{$id}++;
      if (open(my $in,"<","$dir/$id")) {
        while (<$in>) {chomp; my ($key,$value)=split /=/,$_,2; print "$id\t$key\t$value\n" if defined $value}
        close($in) or die "$!";
      } elsif (-e "$dir/$id") {die "cannot read chain record $id: $!\n"}
    }
  ' "$dir")" || return 1
}

# No catalog reads or per-ancestor processes. Missing historical facts never
# establish membership: parent stable IDs must agree with live parent panes.
_chain_profile_scope() {
  { printf '%s\n' "$chain_profile_panes"; printf '\036\n'; printf '%s\n' "$chain_profile_records"; } | perl -MMIME::Base64 -MJSON::PP -MEncode=decode,FB_CROAK,LEAVE_SRC -e '
    use strict; use warnings; my ($mode,$owner)=@ARGV; my (%p,%r,%ids); my @order;
    while (<STDIN>) {
      chomp; last if $_ eq "\036";
      my @f=split /\t/,$_,-1; next if exists $p{$f[0]};
      $p{$f[0]}=\@f; push @order,$f[0]; $ids{$f[13]}++ if length($f[13]//"");
    }
    while (<STDIN>) {chomp; my ($id,$k,$v)=split /\t/,$_,3; $r{$id}{$k}=$v if defined $v}
    sub root {
      my ($pane)=@_; my (%seen,@visited);
      while (1) {
        return unless exists($p{$pane}) && !$seen{$pane}++;
        my $f=$p{$pane}; my $id=$f->[13]//""; my $rec=$r{$id}//{};
        return unless length($f->[1]//"") && ($f->[9]//"") ne "1" && ($f->[11]//"") ne "1" && $id =~ /^a[0-9a-f]{12}$/ && $ids{$id}==1;
        return if length($rec->{agent_id}//"") && $rec->{agent_id} ne $id;
        return if length($rec->{pane}//"") && $rec->{pane} ne $pane;
        return if length($rec->{closed}//"");
        push @visited,$id;
        my $parent=$f->[3]//"";
        if (!length $parent) {
          return unless ($f->[2]//"") eq "main" && !length($rec->{parent}//"");
          for (@visited) {return if length($r{$_}{chain_root}//"") && $r{$_}{chain_root} ne $id}
          return ($id,$pane);
        }
        return unless exists($p{$parent}) && length($rec->{parent}//"") && $rec->{parent} eq ($p{$parent}[13]//"");
        $pane=$parent;
      }
    }
    my ($root,$pane)=root($owner); exit 0 unless defined($root) || ($mode eq "actual" && exists($p{$owner}));
    if ($mode eq "root") {print "$root\n$pane\n",($r{$root}{chain_active}//""),"\n"; exit}
    print "members (launch arguments):\nPANE\tNAME\tROLE\tAGENT\tLAUNCH ARGS\tLAUNCH PROFILE\tLAUNCH REVISION\n";
    for my $member (@order) {
      if ($mode eq "actual") {next if $member ne $owner}
      else {my ($member_root)=root($member); next unless defined($member_root) && $member_root eq $root}
      my $f=$p{$member}; my $v=$r{$f->[13]}//{};
      my $encoded=$v->{cli_args}//""; my $args="unknown";
      if (length $encoded) {
        my $bytes=decode_base64($encoded);
        if ($encoded =~ /\A[A-Za-z0-9+\/]+={0,2}\z/ && encode_base64($bytes,"") eq $encoded && $bytes =~ /\0\z/) {
          my @argv=split /\0/,$bytes,-1; pop @argv;
          @argv=map {my $value=$_; eval {decode("UTF-8",$value,FB_CROAK|LEAVE_SRC)} // $value} @argv;
          $args=encode_json(\@argv);
        }
      } elsif (($v->{cli_args_known}//"") eq "1") {$args="-"}
      print join("\t",$member,$f->[1],($f->[2]||"unknown"),($v->{kind}||"unknown"),$args,($v->{chain_launch_profile}||"unknown"),($v->{chain_launch_revision}||"unknown")),"\n";
    }
  ' "$1" "$2"
}

chain_profile_find_root() {
  local result rest
  chain_profile_root='' chain_profile_root_pane='' chain_profile_blob=''
  [ "${chain_profile_snapshot_ready:-0}" = 1 ] || chain_profile_snapshot || return 1
  result="$(_chain_profile_scope root "$1")" || return 1
  [ -n "$result" ] || return 0
  chain_profile_root="${result%%$'\n'*}"; rest="${result#*$'\n'}"
  chain_profile_root_pane="${rest%%$'\n'*}"
  if [[ "$rest" = *$'\n'* ]]; then chain_profile_blob="${rest#*$'\n'}"; fi
}
chain_profile_require_main() {
  chain_profile_find_root "$1" || return 1
  [ -n "$chain_profile_root" ] && [ "$chain_profile_root_pane" = "$1" ] || { _chain_profile_error 'requires a live parentless explicit main'; return 1; }
}
chain_profile_lookup() {
  chain_profile_name='' chain_profile_revision='' chain_profile_codex_homes=''
  chain_profile_find_root "$1" || return 1
  [ -z "$chain_profile_blob" ] || chain_profile_decode "$chain_profile_blob"
}
chain_profile_publish() {
  valid_agent_id "$1" || { _chain_profile_error 'invalid root ID'; return 1; }
  # Validate without changing the caller selection or consulting current catalog.
  (chain_profile_decode "$2") || return 1
  local dir
  dir="$(sessions_dir)"
  # The launcher has already created its stable-ID record; use must not revive
  # a vanished root. The same lock serializes all ordinary record writers.
  perl -MFcntl=:flock -MFile::Temp=tempfile -e '
    use strict; use warnings; my ($dir,$id,$blob,$expected)=@ARGV;
    open(my $lock,">>","$dir/.record-$id.lock") or die "chain profile: record lock: $!\n";
    $SIG{ALRM}=sub {die "chain profile: publication lock timeout\n"}; alarm 5;
    flock($lock,LOCK_EX) or die "$!"; alarm 0;
    open(my $in,"<","$dir/$id") or die "chain profile: root record unavailable\n";
    my %r; while (<$in>) {chomp; my ($k,$v)=split /=/,$_,2; $r{$k}=$v if defined $v} close($in) or die "$!";
    die "chain profile: root record is stale or closed\n" unless ($r{agent_id}//"") eq $id && !length($r{closed}//"") && !length($r{parent}//"") && (!length($r{chain_root}//"") || $r{chain_root} eq $id);
    $r{chain_active}=$blob;
    my ($out,$tmp)=tempfile(".chain-XXXXXXXX",DIR=>$dir,UNLINK=>1);
    print {$out} "$_=$r{$_}\n" for sort keys %r;
    close($out) or die "$!";
    # Check after waiting for the record lock, immediately before publication.
    open(my $panes,"-|","tmux","list-panes","-a","-F","#{pane_id}\t#{\@agent_id}\t#{\@agent}\t#{\@role}\t#{\@parent}\t#{pane_dead}\t#{\@shell}") or die "$!";
    my (%seen,@matches);
    while (<$panes>) {chomp; my @f=split /\t/,$_,-1; next if $seen{$f[0]}++; push @matches,\@f if ($f[1]//"") eq $id}
    close($panes) or die "chain profile: cannot verify live root\n";
    die "chain profile: root identity is no longer live\n" unless @matches==1;
    my $f=$matches[0];
    die "chain profile: root identity changed before publication\n" unless length($f->[2]) && $f->[3] eq "main" && !length($f->[4]) && $f->[5] ne "1" && $f->[6] ne "1" && (!length($expected) || $f->[0] eq $expected) && (!length($r{pane}//"") || $r{pane} eq $f->[0]);
    rename($tmp,"$dir/$id") or die "chain profile: publish: $!\n";
  ' "$dir" "$1" "$2" "${3:-}"
}

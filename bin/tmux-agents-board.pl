#!/usr/bin/env perl
# One pane snapshot, one read per needed record, no per-agent tmux queries.
use strict;
use warnings;
use Cwd qw(getcwd);
use MIME::Base64 qw(decode_base64);
use JSON::PP;
use Encode qw(decode);
use File::Basename qw(dirname);
use Storable qw(retrieve store);
my ($here) = @ARGV;
my $mission_dir=$ENV{BOARD_MISSION_DIR} // '';
(my $project=$mission_dir) =~ s{.*/}{};
if ($project eq '') {
 if (($ENV{BOARD_JSON}//0)==1) { print JSON::PP->new->canonical->encode({view=>$ENV{BOARD_VIEW}//'current',projects=>[]}),"\n"; exit 0; }
 print 'board: cannot resolve a project for ', (getcwd() // $ENV{PWD} // '.'), "\n";
 exit 0;
}
my @fields = ('P', '#{pane_id}', '#{?@agent,#{@agent},-}', '#{pane_dead}',
 '#{?@perm_since,#{@perm_since},-}', '#{?@state,#{@state},-}', '#{?@parent,#{@parent},-}',
 '#{session_name}', '#{?@activity,#{@activity},-}', '#{pane_current_path}',
 '#{session_name}:#{window_index}', '#{?@attention_since,#{@attention_since},-}',
 '#{?@msg_waiting_since,#{@msg_waiting_since},-}', '#{window_id}', '#{?@agent_id,#{@agent_id},-}',
 '#{@state_since}', '#{@worked}', '#{@last_turn}', '#{@turns}', '#{@turn_start}', '#{@started}',
 '#{?@member,#{@member},0}', '#{?@tracked,#{@tracked},0}', '#{?@shell,#{@shell},0}',
 '-', '-', '-', '-', '#{pane_width}', '#{@role}', '#{@mission}');
open my $tmux, '-|', 'tmux', 'list-panes', '-a', '-F', join("\t", @fields) or die "tmux: $!\n";
my @rows;
while (<$tmux>) { chomp; push @rows, [split /\t/, $_, -1]; }
close $tmux or die "tmux-agents board: cannot read pane snapshot\n";
my $prefix = $ENV{TMUX_AGENTS_PREFIX} || 'agents';
my $cache=$ENV{BOARD_PROJECT_CACHE};
my %projects=($cache && -s $cache) ? %{retrieve($cache)} : ();
sub project {
 my ($path) = @_;
 return $projects{$path} if exists $projects{$path};
 open my $resolve, '-|', 'bash', '-c',
  '. "$1/lib.sh"; mission_directory "$2"', 'board-project', $here, $path
  or die "project: $!\n";
 my $dir=<$resolve> // ''; close $resolve or die "cannot resolve project\n";
 chomp $dir;
 $dir =~ s{.*/}{};
 return $projects{$path}=$dir;
}
sub row_project {
 my ($r)=@_;
 return substr($r->[7],length($prefix)+1) if index($r->[7],"$prefix-")==0;
 return project($r->[9]);
}
my ($self)=grep { $_->[1] eq ($ENV{TMUX_PANE}//'') } @rows;
my $width=$ENV{BOARD_COLUMNS} || ($self ? $self->[28] : ($ENV{COLUMNS}//80));
my $state=($ENV{XDG_STATE_HOME}||"$ENV{HOME}/.local/state").'/tmux-agents';
my $socket=(split /,/, $ENV{TMUX}//'')[0] // ''; $socket =~ s{.*/}{};
my @data;
for my $r (@rows) {
 next if $r->[9] eq '';
 push @data, join("\t",@$r[0..27]);
 next if $r->[2] eq '-' || $r->[3] eq '1' || $r->[23] eq '1';
 my %record;
 if ($r->[14] =~ /^a[0-9a-f]+$/ && open(my $fh,'<',"$state/$socket/sessions/$r->[14]")) {
  while (<$fh>) { chomp; my ($k,$v)=split /=/,$_,2; $record{$k}=$v if defined $v }
  close $fh;
 }
 my $kind=$record{kind} // ((split /-/, $r->[2])[0]);
 my @args=split /\0/,decode_base64($record{cli_args}//'');
 my $model='default';
 for (my $i=0;$i<@args;$i++) {
  $model=$args[$i+1] if $args[$i] eq '--model' && $i+1<@args;
  $model=$1 if $args[$i] =~ /^--model=(.+)$/;
 }
 for ($kind,$model) { s/[\x00-\x1f\x7f]/ /g }
 push @data,join("\t",'A',$r->[1],$kind,$model,row_project($r),$r->[29] // '');
}
my @boards;
my $view=$ENV{BOARD_VIEW} // 'current';
my @dirs=($mission_dir);
if ($view ne 'current') {
 my $root=dirname($mission_dir);
 if (opendir my $dh,$root) {
  @dirs=map { "$root/$_" } sort grep { !/^\./ && -d "$root/$_" } readdir $dh;
  closedir $dh;
 } else { @dirs=(); }
}
my %agents;
my %row_by_pane=map { $_->[1]=>$_ } @rows;
for my $line (@data) {
 my @v=split /\t/,$line,-1;
 next unless $v[0] eq 'A';
 my $r=$row_by_pane{$v[1]};
 my $status=$r->[4] ne '-' ? 'permission' : $r->[12] ne '-' ? 'message waiting' : $r->[22] ne '1' ? '-' : $r->[5] eq 'needs_you' ? 'needs you' : $r->[5] =~ /^(idle|done|working)$/ ? $r->[5] : ($view eq 'running' ? '-' : 'working');
 $agents{$v[1]}={pane=>$v[1],name=>$r->[2],parent=>$r->[6],kind=>$v[2],model=>$v[3],project=>$v[4],role=>$v[5],mission=>$r->[30] // '',status=>$status,activity=>$r->[8]};
}
# Running keeps active nodes and their ancestors, never idle sibling branches.
my (%running_panes, %running_owners, %running_projects, %running_missions);
for my $pane (keys %agents) {
 my $r=$agents{$pane};
 next unless $r->{status} =~ /^(working|needs you|permission|message waiting)$/;
 my $p=$pane; my %seen;
 while ($agents{$p} && !$seen{$p}++) {
  $running_panes{$p}=1;
  $running_owners{$agents{$p}{name}}=1;
  $running_projects{$agents{$p}{project}}=1;
  $running_missions{$agents{$p}{project}}{$agents{$p}{mission}}=1 if $agents{$p}{mission};
  $p=$agents{$p}{parent};
 }
}
if ($view eq 'running') {
 @data=grep { my @v=split /\t/,$_,3; $running_panes{$v[1]} } @data;
}
my @base=@data;
for my $directory (@dirs) {
 $mission_dir=$directory;
 ($project=$directory) =~ s{.*/}{};
 my $missing=1;
 my @missions;
 @data=@base;

if (opendir my $dir, $mission_dir) {
 my @files=sort { length($a) <=> length($b) || $a cmp $b }
           grep { /^M[1-9][0-9]*\.mission$/ } readdir $dir;
 closedir $dir;
 for my $file (@files) {
  open my $mission,'<',"$mission_dir/$file" or next;
  my %record;
  while (<$mission>) {
   chomp; my ($key,$value)=split /=/,$_,2;
   $record{$key}=$value if defined $value;
  }
  close $mission;
  # Ignore incomplete or malformed records, including interrupted legacy writes.
  next if grep { !defined($record{$_}) || $record{$_} eq '' || $record{$_} =~ /[\t\r\n]/ }
               qw(id title owner status created updated);
  next unless "$record{id}.mission" eq $file && $record{created} =~ /^[0-9]+$/ && $record{updated} =~ /^[0-9]+$/;
  my ($latest,$done,$done_time)=('','',0);
  my (@log, @entries);
  if (open my $log,'<',"$mission_dir/$record{id}.log") {
   while (<$log>) {
    chomp;
    push @log, $_;
    my ($time,$author,$kind,$text)=split /\t/,$_,4;
    next unless defined($text) && $time =~ /^[0-9]+$/;
    $text =~ s/[\x00-\x1f\x7f]/ /g;
    push @entries, { time=>0+$time, author=>$author, kind=>$kind, text=>$text };
    $latest=$text;
    if ($kind eq 'done') { $done=$text; $done_time=$time; }
   }
   close $log;
  }
  @record{qw(latest done done_time)}=($latest,$done,$done_time);
  # Preserve the published raw log field for JSON clients.
  $record{log}=\@log;
  $record{entries}=\@entries;
  $missing=0;
  push @missions, { %record };
 }
}
@missions=grep { $_->{status} ne 'done' && ($running_owners{$_->{owner}} || $running_missions{$project}{$_->{id}}) } @missions if $view eq 'running';
next if $view eq 'running' && !@missions && !$running_projects{$project};
@missions=sort { $b->{created} <=> $a->{created} || substr($b->{id},1) <=> substr($a->{id},1) } @missions;
# Resolve mission roots once for terminal, JSON and web. Tags are project-local;
# owner fallback supports older panes, but never pulls in main or another mission.
my %roots;
for my $mission (@missions) {
 my @tagged=sort grep { $agents{$_}{project} eq $project && $agents{$_}{mission} eq $mission->{id} } keys %agents;
 my ($owner)=sort grep { $agents{$_}{name} eq $mission->{owner} } keys %agents;
 $mission->{owner_live}=defined($owner) ? JSON::PP::true : JSON::PP::false;
 $mission->{tagged_live}=@tagged ? JSON::PP::true : JSON::PP::false;
 next if $mission->{status} eq 'done';
 my @candidates=@tagged;
 if (!@tagged && defined($owner) && $agents{$owner}{role} ne 'main' && !$agents{$owner}{mission}) {
  @candidates=($owner);
 }
 for my $pane (@candidates) {
  next if $view eq 'running' && !$running_panes{$pane};
  $roots{$pane} //= $mission->{id};
 }
}
# A tag attaches a tree to a mission; it does not flatten every tagged child.
# Keep a separate root only when its nearest attached ancestor belongs elsewhere.
for my $pane (sort keys %roots) {
 my $p=$agents{$pane}{parent}; my %seen=($pane=>1);
 while ($agents{$p} && !$seen{$p}++) {
  if ($roots{$p}) {
   delete $roots{$pane} if $roots{$p} eq $roots{$pane};
   last;
  }
  $p=$agents{$p}{parent};
 }
}
for my $pane (sort keys %roots) { push @data,join("\t",'T',$pane,$roots{$pane}); }
# Keep one last report in unfinished missions whose entire attached tree is done.
# Resolve once so terminal and web use the same candidate, including nested tags.
my (%last_done, %has_active, %keep_done);
for my $row (@rows) {
 my $pane=$row->[1]; next unless $agents{$pane};
 next if $view eq 'running' && !$running_panes{$pane};
 my $p=$pane; my %seen; my $mission='';
 while ($agents{$p} && !$seen{$p}++) {
  if ($roots{$p}) { $mission=$roots{$p}; last }
  $p=$agents{$p}{parent};
 }
 next unless $mission;
 if ($agents{$pane}{status} ne 'done') { $has_active{$mission}=1; next }
 my $previous=$last_done{$mission};
 my $since=$row->[15] =~ /^[0-9]+$/ ? $row->[15] : 0;
 my $old=$previous ? $row_by_pane{$previous}[15] : '';
 $old=0 unless $old =~ /^[0-9]+$/;
 $last_done{$mission}=$pane if !$previous || $since>$old;
}
for my $mission (keys %last_done) {
 next if $has_active{$mission};
 $keep_done{$last_done{$mission}}=1;
 push @data,join("\t",'F',$last_done{$mission});
}

# Match board_short: strip the kind and the complete mission project prefix,
# and retain full names when different authors/agents would share a label.
my (%short_names, %short_counts);
my @names=(map { $agents{$_}{name} } grep { $view ne 'running' || $running_panes{$_} } keys %agents);
push @names,map { ($_->{owner}, map { $_->{author} } @{$_->{entries}}) } @missions;
my $name_project=$project eq 'home' ? '~' : $project;
for my $name (@names) {
 next if exists $short_names{$name};
 (my $short=$name)=~s/^[^-]+-//;
 $short=index($short,"$name_project-")==0 ? substr($short,length($name_project)+1) : $name;
 $short_names{$name}=$short;
 $short_counts{$short}++;
}
for my $mission (@missions) {
 for my $entry (@{$mission->{entries}}) {
  my $short=$short_names{$entry->{author}};
  $entry->{short_author}=$short_counts{$short}>1 ? $entry->{author} : $short;
 }
}
for my $record (@missions) {
 my $history_open=index($ENV{BOARD_EXPANDED}//'',"|$project/$record->{id}|")>=0 ? 1 : 0;
 push @data,join("\t",'M',@{$record}{qw(id title owner status updated created latest done done_time)},scalar(@{$record->{log}}),$history_open,($record->{owner_live} || $record->{tagged_live} ? 1 : 0));
 my @lines=@{$record->{log}};
 my $limit=$ENV{BOARD_LOG} || 0;
 $limit=scalar(@lines) if $history_open;
 @lines=splice(@lines,-$limit) if $limit && @lines>$limit;
 push @data,map { join("\t",'L',$record->{id},$_) } @lines if $limit;

}
push @data,join("\t",'B',$project,$width,$missing);
push @boards,{project=>$project, missions=>\@missions, roots=>{%roots}, keep_done=>{%keep_done}, data=>[@data]};
}
my @keys;
for my $board (@boards) {
 my @done=sort { ($b->{done_time} || $b->{updated}) <=> ($a->{done_time} || $a->{updated}) } grep { $_->{status} eq 'done' } @{$board->{missions}};
 my %recent=map { $_->{id}=>1 } @done[0..($#done<2 ? $#done : 2)];
 push @keys,map { "$board->{project}/$_->{id}" } grep { $_->{status} ne 'done' || $recent{$_->{id}} || ($ENV{BOARD_ALL}//0)==1 } @{$board->{missions}};
}
my $cursor=($ENV{BOARD_CURSOR}//0);
$cursor=0 if $cursor<0 || $cursor>=@keys;
$ENV{BOARD_SELECTED}=@keys ? $keys[$cursor] : '';
if ($ENV{BOARD_SELECTION_FILE}) {
 open my $selection,'>',$ENV{BOARD_SELECTION_FILE} or die "selection: $!";
 print {$selection} ($ENV{BOARD_SELECTED} || '-')," ",scalar(@keys),"\n";
 close $selection;
}
if (($ENV{BOARD_JSON}//0) != 1) {
 $ENV{LIST_NOW}=time;
 $ENV{LIST_BOARD}=1; $ENV{LC_ALL}='C';
 if ($view eq 'running' && !@boards) {
  print substr('Nothing running right now',0,($width>=2 ? $width : 80)),"\n";
 }
 my $first=1;
 for my $board (@boards) {
  unless ($first) {
   my $rule="─" x ($width>=2 ? $width : 80);
   print "\n", (($ENV{BOARD_COLOR}//0)==1 ? "\033[2m$rule\033[0m" : $rule), "\n";
  }
  $first=0;
  open my $awk,'|-','awk','-f',"$here/tmux-agents-list.awk" or die "awk: $!\n";
  print {$awk} join("\n",@{$board->{data}}),"\n";
  close $awk or die "tmux-agents board: rendering failed\n";
 }
}
delete $_->{data} for @boards;
store(\%projects,$cache) if $cache;
if (($ENV{BOARD_JSON}//0) == 1) {
 for my $board (@boards) {
  my %included;
  my %roots=%{$board->{roots}};
  for my $pane (keys %agents) {
   next if $view eq 'running' && !$running_panes{$pane};
   my $p=$pane; my %seen;
   while ($agents{$p} && !$seen{$p}++) {
    if ($agents{$p}{project} eq $board->{project} || $roots{$p}) { $included{$pane}=1; last }
    $p=$agents{$p}{parent};
   }
  }
  my %seen;
  my $tree; $tree=sub {
   my ($p)=@_; return () if $seen{$p}++;
   my $ancestor=$p; my %walk; my $mission='';
   while ($agents{$ancestor} && !$walk{$ancestor}++) {
    if ($roots{$ancestor}) { $mission=$roots{$ancestor}; last; }
    $ancestor=$agents{$ancestor}{parent};
   }
   return { %{$agents{$p}}, board_mission=>$mission, keep_done=>($board->{keep_done}{$p} ? JSON::PP::true : JSON::PP::false), children=>[map { $tree->($_) } sort grep { $included{$_} && !$roots{$_} && $agents{$_}{parent} eq $p } keys %agents] };
  };
  my @roots=map { $tree->($_) } sort grep { $roots{$_} || !$included{$agents{$_}{parent}} } keys %included;
  push @roots,map { $tree->($_) } sort grep { !$seen{$_} } keys %included;
  $board->{agents}=\@roots;
  delete $board->{roots};
  delete $board->{keep_done};
 }
 # Snapshot strings originate as UTF-8 bytes; decode before JSON escaping.
 my $json=JSON::PP->new->canonical->encode({view=>$view,projects=>\@boards});
 print JSON::PP->new->utf8->canonical->encode(JSON::PP->new->decode(decode('UTF-8',$json))),"\n";
}

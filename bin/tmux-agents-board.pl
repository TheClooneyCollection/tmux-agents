#!/usr/bin/env perl
# One pane snapshot, bounded local-option batches, one read per needed record.
use strict;
use warnings;
use Cwd qw(getcwd);
use MIME::Base64 qw(decode_base64);
use JSON::PP;
use Encode qw(decode);
use File::Basename qw(dirname);
use Storable qw(retrieve store);
my ($here) = @ARGV;
require "$here/tmux-agents-board-git.pl";
use IPC::Open2;
my $helper_limit=0+($ENV{BOARD_HELPER_LIMIT} // 5);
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
my $registry_socket = (split /,/, $ENV{TMUX} || 'direct')[0];
$registry_socket =~ s{.*/}{};
my $registry = ($ENV{XDG_STATE_HOME} || "$ENV{HOME}/.local/state")."/tmux-agents/$registry_socket/registry";
open my $tmux, '-|', 'python3', '-S', "$here/tmux_agents_core.py", 'board', $registry, join("\t", @fields) or die "tmux: $!\n";
my @rows;
while (<$tmux>) { chomp; push @rows, [split /\t/, $_, -1]; }
close $tmux or die "tmux-agents board: cannot read pane snapshot\n";
# Effective formats inherit global/session values and can pick an active pane's
# value. Read the two local option scopes explicitly, deduplicating linked IDs.
# Non-value output quotes control characters onto one line; arbitrary option
# contents cannot impersonate the resolved-ID boundary, including unset values.
my %locations=map { ($_->[1]=>1, $_->[13]=>1) } grep { $_->[1] !~ /^a[0-9a-f]{12}$/ } @rows;
my @locations=sort keys %locations;
my %hidden;
while (@locations) {
 my @batch=splice(@locations,0,64);
 my @commands;
 for my $id (@batch) {
  die "tmux-agents board: invalid location ID\n" unless $id =~ /^(?:%|@)[0-9]+$/;
  push @commands,';' if @commands;
  push @commands,'show-options',($id =~ /^@/ ? '-wq' : '-pq'),'-t',$id,'@hidden',
   ';','display-message','-p','-t',$id,"board-hidden:".($id =~ /^@/ ? 'w' : 'p').substr($id,1).
    ($id =~ /^@/ ? ':#{window_id}' : ':#{pane_id}');
 }
 open my $options,'-|','tmux',@commands or die "tmux: $!\n";
 local $/; my $output=<$options> // '';
 close $options or die "tmux-agents board: cannot read local visibility options\n";
 for my $id (@batch) {
  my $marker='board-hidden:'.($id =~ /^@/ ? 'w' : 'p').substr($id,1).":$id";
  # A vanished target or incomplete command queue invalidates this snapshot.
  $output =~ s/\A((?:[^\n]*\n)?)\Q$marker\E\n//
   or die "tmux-agents board: incomplete local visibility options\n";
  my $value=$1; $value =~ s/\n\z//;
  $hidden{$id}=1 if $value eq '@hidden 1' || $value eq '@hidden true';
 }
 die "tmux-agents board: unexpected local visibility options\n" if length $output;
}
my @inventory=@rows;
my %inventory=map { $_->[1]=>$_ } @inventory;
my %excluded=map { $_->[1]=>1 } grep { $hidden{$_->[1]} || $hidden{$_->[13]} } @inventory;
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
# Preserve project placement supplied by the original ancestry. This structural
# context never supplies live content or edges from an excluded location.
my (%placement, %tag_projects, %original_projects, %project_paths, %had_project, %has_project, %excluded_names);
# Linked windows retain the same last-row project association as the live map.
for my $pane (sort keys %inventory) {
 my $r=$inventory{$pane};
 next if $r->[9] eq '' || $r->[2] eq '-' || $r->[3] eq '1' || $r->[23] eq '1';
 my $own_project=row_project($r);
 $original_projects{$pane}=$own_project;
 $had_project{$own_project}=1;
 push @{$project_paths{$own_project}},$r->[9];
 $excluded_names{$r->[2]}=1 if $excluded{$r->[1]};
 next if $excluded{$r->[1]};
 $tag_projects{$r->[1]}{$own_project}=1;
 my $p=$r->[1]; my %seen;
 while ($inventory{$p} && !$seen{$p}++) {
  my $ancestor=$inventory{$p};
  last if $ancestor->[9] eq '' || $ancestor->[2] eq '-' || $ancestor->[3] eq '1' || $ancestor->[23] eq '1';
  my $group=row_project($ancestor);
  $placement{$r->[1]}{$group}=1; $has_project{$group}=1;
  $p=$ancestor->[6];
 }
}
# Keep the original graph intact for mission association before severing edges.
@rows=map { [@$_] } grep { !$excluded{$_->[1]} } @rows;
for my $r (@rows) { $r->[6]='-' if $excluded{$r->[6]}; }
my $state=($ENV{XDG_STATE_HOME}||"$ENV{HOME}/.local/state").'/tmux-agents';
my $socket=(split /,/, $ENV{TMUX}//'')[0] // ''; $socket =~ s{.*/}{};
# Read session records once, including closed mission crew.
my %sessions;
if (opendir my $dh,"$state/$socket/sessions") {
 for my $id (grep { /^a[0-9a-f]+$/ } readdir $dh) {
  open my $fh,'<',"$state/$socket/sessions/$id" or next;
  my %record;
  while (<$fh>) { chomp; my ($k,$v)=split /=/,$_,2; $record{$k}=$v if defined $v; }
  close $fh; $sessions{$id}=\%record;
 }
 closedir $dh;
}
my @data;
for my $r (@rows) {
 next if $r->[9] eq '';
 push @data, join("\t",@$r[0..27]);
 next if $r->[2] eq '-' || $r->[3] eq '1' || $r->[23] eq '1';
 my %record=%{$sessions{$r->[14]} || {}};
 my $kind=$record{kind} // ((split /-/, $r->[2])[0]);
 my @args=split /\0/,decode_base64($record{cli_args}//'');
 my $model='default';
 for (my $i=0;$i<@args;$i++) {
  $model=$args[$i+1] if $args[$i] eq '--model' && $i+1<@args;
  $model=$1 if $args[$i] =~ /^--model=(.+)$/;
 }
 for ($kind,$model) { s/[\x00-\x1f\x7f]/ /g }
 push @data,join("\t",'A',$r->[1],$kind,$model,row_project($r),$r->[29] // '');
 push @data,map { join("\t",'G',$r->[1],$_) } sort keys %{$placement{$r->[1]} || {}};
}
my $current_project=$project;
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
  $running_projects{$_}=1 for keys %{$placement{$p} || {}};
  if ($agents{$p}{mission}) {
   $running_missions{$_}{$agents{$p}{mission}}=1 for keys %{$tag_projects{$p} || {}};
  }
  $p=$agents{$p}{parent};
 }
}
if ($view eq 'running') {
 @data=grep { my @v=split /\t/,$_,3; $running_panes{$v[1]} } @data;
}
sub ordered_missions {
 # Keep continuation families together, preserving newest-first root ordering.
 # Missing roots use the earliest surviving continuation as the family date.
 my @missions=@_;
 my %family_created;
 for my $m (@missions) {
  my ($root)=split /-/, $m->{id};
  $family_created{$root}=$m->{created} if !exists($family_created{$root}) || $m->{created}<$family_created{$root};
 }
 for my $m (@missions) { $family_created{$m->{id}}=$m->{created} if $m->{id} !~ /-/; }
 return sort {
  my ($ar,$an)=split /-/,substr($a->{id},1);
  my ($br,$bn)=split /-/,substr($b->{id},1);
  $family_created{"M$br"} <=> $family_created{"M$ar"} || $br <=> $ar || ($an // 0) <=> ($bn // 0)
 } @missions;
}
my @base=@data;
# One counter per snapshot. Feed the exact log already read for JSON clients.
my $counter=open2(my $counts, my $logs, 'python3', '-S', "$here/tmux_agents_mission.py", 'counts');
for my $directory (@dirs) {
 $mission_dir=$directory;
 ($project=$directory) =~ s{.*/}{};
 my $repo='';
 if (($ENV{BOARD_JSON}//0)==1) {
  # Repository identity also backs saved documents and Git history. Preserve
  # the original structural paths without restoring any excluded live fields.
  my @paths=@{$project_paths{$project} || []};
  unshift @paths,getcwd() if $project eq $current_project;
  my %tried;
  for my $path (@paths) { next if $tried{$path}++; $repo=board_repo_root($path); last if $repo; }
 }
 my $missing=1;
 my @missions;
 @data=@base;

if (opendir my $dir, $mission_dir) {
 my @files=sort { length($a) <=> length($b) || $a cmp $b }
           grep { /^M[1-9][0-9]*(?:-[1-9][0-9]*)?\.mission$/ } readdir $dir;
 closedir $dir;
 for my $file (@files) {
  open my $mission,'<',"$mission_dir/$file" or next;
  my %record; my @docs; my %doc; my %doc_roots;
  while (<$mission>) {
   chomp; my ($key,$value)=split /=/,$_,2;
   if ($key eq 'doc' && defined $value) {
    push @docs,{path=>$value,source=>'set'} unless $doc{$value}++;
   } elsif ($key eq 'doc-root' && defined $value && $value =~ /^(repo|worktree):(.*)$/) {
    $doc_roots{$2}=$1;
   } else { $record{$key}=$value if defined $value; }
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
  print {$logs} JSON::PP->new->ascii->encode(\@log),"\n";
  my $count=<$counts> // die "missing mission helper count\n";
  $record{helpers}=0+$count;
  $record{helper_limit}=$helper_limit;
  $record{log}=\@log;
  $record{entries}=\@entries;
  $record{goal}//=''; $record{docs}=\@docs;
  $record{commits}=[]; $record{crew}=[];
  $record{needs_you}=JSON::PP::false; $record{ask}='';
  if (($ENV{BOARD_JSON}//0)==1) {
   my $worktree=$record{worktree}//'';
   $worktree=File::Spec->rel2abs($worktree,$repo || getcwd()) if $worktree;
   $repo=board_repo_root($worktree) if !$repo && $worktree;
   my $git=board_git_data($worktree || $repo,$record{branch}//'',\@entries,$state,"$project/$record{id}");
   $record{commits}=$git->{commits};
   my @files=(@docs,@{$git->{docs}}); @docs=(); %doc=();
   for my $entry (@entries) {
    # Quotes permit spaces; unquoted paths stop at prose punctuation.
    while ($entry->{text} =~ /["'`]([^"'`\n]+\.md)["'`]|([^\s"'`<>()[\]]+\.md)\b/g) {
     push @files,{path=>defined($1) ? $1 : $2,source=>'log'};
    }
   }
   for my $file (@files) {
    my $d=$file->{source} eq 'set' && $doc_roots{$file->{path}}
      ? {path=>$file->{path},root=>$doc_roots{$file->{path}},source=>'set'}
      : board_doc($file->{path},$file->{source},$repo,$worktree,$file->{source} eq 'log');
    push @docs,$d if $d && !$doc{"$d->{root}/$d->{path}"}++;
   }
   my %reports;
   for my $entry (@entries) {
    next unless $entry->{kind} =~ /^(?:report|request|note)$/;
    my $r=eval { JSON::PP->new->decode($entry->{text}) };
    next unless ref($r) eq 'HASH' && ($r->{report}//'') =~ /^[rm][0-9a-f]{12}$/ &&
      ($r->{expires}//'') =~ /^[0-9]+$/ && $r->{expires}>time && ($r->{time}//'') =~ /^[0-9]+$/ && defined $r->{summary} && !ref($r->{summary});
    my @stored=grep { -f $_ && !-l $_ } glob("$state/*/messages/$r->{report}.txt");
    next unless @stored==1;
    push @docs,{report=>$r->{report},summary=>$r->{summary},time=>0+$r->{time},expires=>0+$r->{expires},source=>'report'} unless $reports{$r->{report}}++;
   }
  }
  # Report metadata stays in the raw log contract; visible history shows its summary.
  for my $entry (@entries) {
   next unless $entry->{kind} =~ /^(?:report|request|note)$/;
   my $r=eval { JSON::PP->new->decode($entry->{text}) };
   if (ref($r) eq 'HASH' && defined($r->{summary}) && !ref($r->{summary})) {
    $entry->{text}=$r->{summary}; $entry->{text} =~ s/[\x00-\x1f\x7f]/ /g;
   }
  }
  $record{latest}=$entries[-1]{text} if @entries;
  $missing=0;
  push @missions, { %record };
 }
}
# Resolve the original project tree using the same tag/legacy-owner precedence.
# Only an explicitly tagged surviving pane may recover a matching association
# across a filtered location; no original parent edge becomes a displayed edge.
my %original_roots;
for my $mission (ordered_missions(@missions)) {
 next if $mission->{status} eq 'done';
 my @tagged=sort grep { $original_projects{$_} eq $project && ($inventory{$_}[30] // '') eq $mission->{id} } keys %original_projects;
 my ($owner)=sort grep { $inventory{$_}[2] eq $mission->{owner} } keys %original_projects;
 my @candidates=@tagged;
 if (!@tagged && defined($owner) && ($inventory{$owner}[29] // '') ne 'main' && !($inventory{$owner}[30] // '')) {
  @candidates=($owner);
 }
 for my $pane (@candidates) { $original_roots{$pane} //= $mission->{id}; }
}
for my $pane (keys %agents) {
 my $tag=$agents{$pane}{mission};
 # Saved owner roots can place the entire tree outside the project directory.
 next unless $tag && !$tag_projects{$pane}{$project};
 my $p=$pane; my %seen; my $crossed_hidden=0;
 while (exists($original_projects{$p}) && !$seen{$p}++) {
  my $r=$inventory{$p};
  last if $p ne $pane && ($r->[30] // '') ne '' && $r->[30] ne $tag;
  $crossed_hidden=1 if $excluded{$p};
  if ($original_roots{$p}) {
   if ($crossed_hidden && $original_roots{$p} eq $tag) {
    $tag_projects{$pane}{$project}=1;
    $running_missions{$project}{$tag}=1 if $running_panes{$pane};
   }
   last;
  }
  $p=$r->[6];
 }
}
next if !@missions && $had_project{$project} && !$has_project{$project};
@missions=grep { $_->{status} ne 'done' && ($running_owners{$_->{owner}} || $running_missions{$project}{$_->{id}}) } @missions if $view eq 'running';
next if $view eq 'running' && !@missions && !$running_projects{$project};
@missions=ordered_missions(@missions);
# Resolve mission roots once for terminal, JSON and web. Tags are project-local;
# owner fallback supports older panes, but never pulls in main or another mission.
my %roots;
for my $mission (@missions) {
 my @tagged=sort grep { $tag_projects{$_}{$project} && $agents{$_}{mission} eq $mission->{id} } keys %agents;
 my ($owner)=sort grep { $agents{$_}{name} eq $mission->{owner} } keys %agents;
 $mission->{owner_live}=defined($owner) ? JSON::PP::true : JSON::PP::false;
 $mission->{tagged_live}=@tagged ? JSON::PP::true : JSON::PP::false;
 next if $mission->{status} eq 'done';
 my @candidates=@tagged;
 if (defined($owner) && $agents{$owner}{role} ne 'main' && !$agents{$owner}{mission} &&
     (!@tagged || ($original_roots{$owner} // '') eq $mission->{id})) {
  push @candidates,$owner;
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

# Crew survives closed panes and includes every author, with live state taking precedence.
my %agent_usage;
for my $mission (@missions) {
 my %crew;
 my $member=sub {
  my ($name)=@_;
  return $crew{$name} ||= {name=>$name,short=>$name,role=>'',kind=>'',status=>'gone',first=>0,last=>0,entries=>0,activity=>''};
 };
 for my $entry (@{$mission->{entries}}) {
  my $c=$member->($entry->{author});
  $c->{first}=$entry->{time} if !$c->{first} || $entry->{time}<$c->{first};
  if ($entry->{time}>=$c->{last}) { $c->{last}=$entry->{time}; $c->{activity}=$entry->{text}; }
  $c->{entries}++;
 }
 for my $id (sort keys %sessions) {
  my $r=$sessions{$id};
  next unless ($r->{mission}//'') eq $mission->{id} && $r->{name};
  next unless $r->{dir} && project($r->{dir}) eq $project;
  my $c=$member->($r->{name});
  $c->{kind}=$r->{kind}//''; $c->{role}=$r->{role}//'';
  my $first=$r->{started}//0;
  $c->{first}=0+$first if $first =~ /^[0-9]+$/ && $first && (!$c->{first} || $first<$c->{first});
  my $last=$r->{closed}//0;
  $c->{last}=0+$last if $last =~ /^[0-9]+$/ && $last>$c->{last};
 }
 for my $pane (sort keys %agents) {
  my $a=$agents{$pane};
  next unless ($tag_projects{$pane}{$project} && $a->{mission} eq $mission->{id}) || ($a->{project} eq $project && $crew{$a->{name}});
  my $c=$member->($a->{name}); my $r=$row_by_pane{$pane};
  $c->{kind}=$a->{kind}; $c->{role}=$a->{role};
  $c->{status}=$a->{status} =~ /^(working|needs you|idle|done)$/ ? $a->{status} : $a->{status} eq 'permission' ? 'needs you' : $a->{status} eq 'message waiting' ? 'working' : 'idle';
  $c->{status}='needs you' if $r->[5] eq 'needs_you';
  $c->{activity}=$a->{activity} eq '-' ? '' : $a->{activity};
  my $first=$r->[20] || 0; my $last=$r->[15] || 0;
  $c->{first}=0+$first if $first =~ /^[0-9]+$/ && $first && (!$c->{first} || $first<$c->{first});
  $c->{last}=0+$last if $last =~ /^[0-9]+$/ && $last>$c->{last};
 }
 # Attach usage to mission interfaces, including historical/offline owners.
 for my $c (values %crew) {
  next unless $c->{role} eq 'interface' || ($c->{name} eq $mission->{owner} && !$c->{role} && $c->{name} =~ /(?:^|-)interface(?:-|$)/);
  @{$c}{qw(helpers helper_limit)}=@{$mission}{qw(helpers helper_limit)};
 }
 for my $pane (keys %agents) {
  my $a=$agents{$pane};
  next unless $tag_projects{$pane}{$project};
  next unless ($a->{mission} eq $mission->{id} && $a->{role} eq 'interface') || ($a->{name} eq $mission->{owner} && ($a->{role} eq 'interface' || (!$a->{role} && $a->{name} =~ /(?:^|-)interface(?:-|$)/)));
  # An explicit pane tag wins; otherwise keep the first matching mission.
  next if exists($agent_usage{$pane}) && $a->{mission} ne $mission->{id};
  $agent_usage{$pane}={map { $_=>$mission->{$_} } qw(helpers helper_limit)};
  push @data,join("\t",'H',$pane,$mission->{helpers},$mission->{helper_limit});
 }
 $mission->{crew}=[map { $crew{$_} } sort keys %crew];
 $mission->{needs_you}=($mission->{status} eq 'needs-decision' || grep { $_->{status} eq 'needs you' } values %crew) ? JSON::PP::true : JSON::PP::false;
 if ($mission->{needs_you}) {
  for my $entry (reverse @{$mission->{entries}}) {
   next unless $entry->{kind} =~ /^(needs-decision|decision-request)$/ || $entry->{text} =~ /^(?:needs-decision|decision-request)[: ]/;
   $mission->{ask}=$entry->{text}; last;
  }
 }
}

# Match board_short: strip the kind and the complete mission project prefix,
# and retain full names when different authors/agents would share a label.
my (%short_names, %short_counts);
my @names=(map { $agents{$_}{name} } grep { $view ne 'running' || $running_panes{$_} } keys %agents);
push @names,map { ($_->{owner}, (map { $_->{author} } @{$_->{entries}}), (map { $_->{name} } @{$_->{crew}})) } @missions;
my $name_project=$project eq 'home' ? '~' : $project;
for my $name (@names) {
 next if exists $short_names{$name};
 (my $short=$name)=~s/^[^-]+-//;
 $short=index($short,"$name_project-")==0 ? substr($short,length($name_project)+1) : $name;
 $short_names{$name}=$short;
 $short_counts{$short}++;
}
for my $mission (@missions) {
 for my $c (@{$mission->{crew}}) {
  my $short=$short_names{$c->{name}};
  $c->{short}=$short_counts{$short}>1 ? $c->{name} : $short;
 }
 for my $entry (@{$mission->{entries}}) {
  my $short=$short_names{$entry->{author}};
  $entry->{short_author}=$short_counts{$short}>1 ? $entry->{author} : $short;
 }
}
for my $record (@missions) {
 my $history_open=index($ENV{BOARD_EXPANDED}//'',"|$project/$record->{id}|")>=0 ? 1 : 0;
 push @data,join("\t",'M',@{$record}{qw(id title owner status updated created latest done done_time)},scalar(@{$record->{log}}),$history_open,($record->{owner_live} || $record->{tagged_live} ? 1 : 0),$record->{goal},($excluded_names{$record->{owner}} ? 1 : 0));
 my @lines=map {
  my @parts=split /\t/,$_,4;
  if (@parts==4 && $parts[2] =~ /^(?:report|request|note)$/) {
   my $r=eval { JSON::PP->new->decode($parts[3]) };
   if (ref($r) eq 'HASH' && defined($r->{summary}) && !ref($r->{summary})) {
    $parts[3]=$r->{summary}; $parts[3] =~ s/[\x00-\x1f\x7f]/ /g;
   }
  }
  join "\t",@parts;
 } @{$record->{log}};
 my $limit=$ENV{BOARD_LOG} || 0;
 $limit=scalar(@lines) if $history_open;
 @lines=splice(@lines,-$limit) if $limit && @lines>$limit;
 push @data,map { join("\t",'L',$record->{id},$_) } @lines if $limit;

}
push @data,join("\t",'B',$project,$width,$missing);
push @boards,{project=>$project, repo=>$repo, missions=>\@missions, roots=>{%roots}, keep_done=>{%keep_done}, usage=>{%agent_usage}, data=>[@data]};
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
    if ($placement{$p}{$board->{project}} || $roots{$p}) { $included{$pane}=1; last }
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
   return { %{$agents{$p}}, %{$board->{usage}{$p} || {}}, board_mission=>$mission, keep_done=>($board->{keep_done}{$p} ? JSON::PP::true : JSON::PP::false), children=>[map { $tree->($_) } sort grep { $included{$_} && !$roots{$_} && $agents{$_}{parent} eq $p } keys %agents] };
  };
  my @roots=map { $tree->($_) } sort grep { $roots{$_} || !$included{$agents{$_}{parent}} } keys %included;
  push @roots,map { $tree->($_) } sort grep { !$seen{$_} } keys %included;
  $board->{agents}=\@roots;
  delete $board->{roots};
  delete $board->{keep_done};
  delete $board->{usage};
 }
 # Snapshot strings originate as UTF-8 bytes; decode before JSON escaping.
 my $json=JSON::PP->new->canonical->encode({view=>$view,projects=>\@boards});
 print JSON::PP->new->utf8->canonical->encode(JSON::PP->new->decode(decode('UTF-8',$json))),"\n";
}

close $logs; close $counts; waitpid($counter,0);

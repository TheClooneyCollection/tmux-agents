# Local, bounded Git enrichment for board JSON. No network or shell commands.
use strict;
use warnings;
use Digest::SHA qw(sha256_hex);
use File::Path qw(make_path);
use File::Spec;

my %board_git_reads;
sub board_git_read {
 my ($repo,@args)=@_;
 return '' unless -d $repo;
 my $key=join "\0",$repo,@args;
 return $board_git_reads{$key} if exists $board_git_reads{$key};
 my $pid=open(my $pipe,'-|');
 return '' unless defined $pid;
 if (!$pid) {
  open STDERR,'>','/dev/null' or exit 1;
  $ENV{GIT_TERMINAL_PROMPT}=0; $ENV{GIT_OPTIONAL_LOCKS}=0;
  exec 'git','--no-pager','-C',$repo,@args;
  exit 1;
 }
 my $out=''; my $ok=eval {
  local $SIG{ALRM}=sub { die "git timeout\n" }; alarm 2;
  while (1) {
   my $n=sysread($pipe,my $chunk,8192);
   die "git read\n" unless defined $n;
   last unless $n;
   $out.=$chunk;
   die "git output limit\n" if length($out)>1048576;
  }
  close $pipe; die "git failed\n" if $?;
  alarm 0; 1;
 };
 alarm 0;
 unless ($ok) { kill 'KILL',$pid; close $pipe; waitpid($pid,0); return ''; }
 $out =~ s/\n$//;
 return $board_git_reads{$key}=$out;
}

sub board_git_data {
 my ($repo,$branch,$entries,$state)=@_;
 return {commits=>[],docs=>[]} unless $repo && -d $repo;
 # Refs are validated independently before use as revisions; names never become options.
 my $head=board_git_read($repo,'rev-parse','--verify','--end-of-options',($branch || 'HEAD'). '^{commit}');
 return {commits=>[],docs=>[]} unless $head =~ /^[0-9a-f]{40,64}$/;
 my $root=board_git_read($repo,'rev-parse','--show-toplevel');
 my $config="$root/.tmux-agents.conf";
 my $branch_base=(-f $config ? board_git_read($repo,'config','--file',$config,'--get','chain.baseBranch') : '') || 'main';
 my $valid=board_git_read($repo,'check-ref-format','--normalize',"refs/heads/$branch_base") eq "refs/heads/$branch_base";
 my $base='';
 for my $ref ($valid ? ("refs/heads/$branch_base","refs/remotes/origin/$branch_base") : ()) {
  $base=board_git_read($repo,'rev-parse','--verify','--end-of-options',"$ref\^{commit}");
  last if $base =~ /^[0-9a-f]{40,64}$/;
 }
 my (%seen,@mentioned);
 for my $entry (reverse @$entries) {
  while ($entry->{text} =~ /\b([0-9a-f]{7,40})\b/g) {
   push @mentioned,$1 unless $seen{$1}++;
   last if @mentioned>=20;
  }
  last if @mentioned>=20;
 }
 my $key=sha256_hex(join "\0",$repo,$head,$base,@mentioned);
 my $dir="$state/board-git";
 my $file="$dir/".sha256_hex(join "\0",$repo,$branch).'.json';
 if (open my $fh,'<',$file) {
  local $/; my $cached=eval { JSON::PP->new->decode(<$fh>) }; close $fh;
  return $cached->{data} if $cached && ($cached->{key}//'') eq $key;
 }
 my (@commits,@docs,%sha,%doc);
 my $parse=sub {
  my ($text,$with_docs)=@_;
  for my $line (split /\n/,$text) {
   if ($line =~ /^COMMIT\t([0-9a-f]+)\t([0-9]+)\t(.*)$/) {
    next if $sha{$1}++ || @commits>=50;
    push @commits,{sha=>substr($1,0,7),subject=>$3,time=>0+$2};
   } elsif ($with_docs && ($line eq 'CHANGELOG.md' || $line =~ m{^docs/.*\.md$}) && !$doc{$line}++ && @docs<100) {
    push @docs,{path=>$line,source=>'branch'};
   }
  }
 };
 if ($branch && $base =~ /^[0-9a-f]{40,64}$/ && $base ne $head) {
  $parse->(board_git_read($repo,'-c','core.quotePath=false','log','-50','--format=COMMIT%x09%H%x09%ct%x09%s','--name-only',"$base..$head",'--'),1);
 }
 for my $ref (@mentioned) {
  last if @commits>=50;
  $parse->(board_git_read($repo,'show','-s','--format=COMMIT%x09%H%x09%ct%x09%s',"$ref\^{commit}",'--'),0);
 }
 my $data={commits=>\@commits,docs=>\@docs};
 eval {
  make_path($dir);
  open my $fh,'>',"$file.$$" or die $!;
  print {$fh} JSON::PP->new->encode({key=>$key,data=>$data});
  close $fh; rename "$file.$$",$file or die $!;
 };
 return $data;
}
1;

sub board_repo_root {
 my ($path)=@_;
 my $common=board_git_read($path,'rev-parse','--git-common-dir');
 return '' unless $common;
 $common=File::Spec->rel2abs($common,$path);
 return Cwd::abs_path(File::Basename::dirname($common)) || '';
}

sub board_doc_expand_home {
 my ($path)=@_;
 $path =~ s{^~/}{$ENV{HOME}/} if $ENV{HOME};
 return $path;
}

sub board_doc {
 my ($path,$source,$repo,$worktree,$existing)=@_;
 $path=board_doc_expand_home($path);
 return unless $source eq 'set' || $path =~ /\.md$/;
 my @roots=grep { $_->[1] } (['worktree',$worktree],['repo',$repo]);
 @roots=(['repo',Cwd::getcwd()]) unless @roots;
 for my $root (@roots) {
  my $absolute=File::Spec->rel2abs($path,$root->[1]);
  next if $existing && !-f $absolute;
  $absolute=Cwd::abs_path($absolute) || File::Spec->canonpath($absolute);
  for my $candidate (@roots) {
   my $base=Cwd::abs_path($candidate->[1]) || $candidate->[1];
   if (index($absolute,"$base/")==0) {
    return {path=>substr($absolute,length($base)+1),root=>$candidate->[0],source=>$source};
   }
  }
  my $home=$ENV{HOME} ? Cwd::abs_path($ENV{HOME}) : '';
  $absolute='~/'.substr($absolute,length($home)+1) if $home && index($absolute,"$home/")==0;
  return {path=>$absolute,root=>'repo',source=>$source};
 }
 return;
}
1;

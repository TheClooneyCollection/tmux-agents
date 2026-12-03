# Shared lifetime helper usage for mission dispatch, show and board snapshots.
use strict;
use warnings;
sub mission_helper_limit {
 open my $tmux, '-|', 'sh', '-c', 'exec tmux show-option -gqv @tmux_agents_interface_limit 2>/dev/null' or return 5;
 my $limit=<$tmux> // ''; my $ok=close $tmux;
 chomp $limit;
 return $ok && $limit =~ /^[1-9][0-9]*$/ ? 0+$limit : 5;
}
sub mission_helper_count {
 my ($lines)=@_;
 return scalar grep {
  my @parts=split /\t/,$_, -1;
  @parts>=4 && ($parts[2] eq 'spawn' || $parts[2] eq 'progress') &&
   $parts[3] =~ /^spawned [^ ]+ \([^() ]+\)$/ && $parts[3] !~ / \(interface\)$/
 } @$lines;
}
unless (caller) {
 my $limit=mission_helper_limit();
 if (($ARGV[0] // '') eq '--limit') { print "$limit\n"; exit 0; }
 my @lines;
 if (open my $log,'<',$ARGV[0]) { @lines=<$log>; close $log; chomp @lines; }
 print mission_helper_count(\@lines), " $limit\n";
}
1;

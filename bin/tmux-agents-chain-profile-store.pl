#!/usr/bin/env perl
# Byte-safe catalog transactions. Only this process writes catalog files.
use strict;
use warnings;
use Fcntl qw(:flock O_RDONLY);
use File::Path qw(make_path);
use File::Temp qw(tempfile);
use FindBin qw($Bin);

sub fail { die "chain-profile: $_[0]\n" }
sub name_ok {
    my ($name) = @_;
    defined($name) && $name =~ /\A[A-Za-z0-9][A-Za-z0-9._-]*\z/
        or fail('invalid profile name');
    return $name;
}
my @roles = qw(main designer interface worker reviewer runner researcher);
sub canonical {
    my ($bytes) = @_;
    $bytes !~ /[\x00-\x08\x0b-\x1f\x7f]/ or fail('control byte in definition');
    $bytes =~ s/\n\z//;
    my %rows;
    for my $line (split /\n/, $bytes, -1) {
        my @fields = split /\t/, $line, -1;
        @fields == 3 or fail('each row needs exactly three tab-separated fields');
        my ($role, $agent, $args) = @fields;
        $role = 'interface' if $role eq 'secondary';
        grep($_ eq $role, @roles) or fail("unknown role '$role'");
        !exists($rows{$role}) or fail("duplicate role '$role'");
        length($agent) or fail("empty agent for $role");
        $args = '' if $args eq 'none';
        $rows{$role} = "$role\t$agent\t$args\n";
    }
    for my $role (@roles) { exists($rows{$role}) or fail("missing role '$role'") }
    return join '', @rows{@roles};
}
sub read_bytes {
    my ($file) = @_;
    open my $fh, '<:raw', $file or fail("cannot read $file: $!");
    local $/;
    my $bytes = <$fh>;
    close $fh or fail("cannot close $file: $!");
    return $bytes // '';
}
sub validate {
    my ($rows) = @_;
    # No catalog access in this entrypoint: safe while holding our write lock.
    my $pid = open my $child, '|-';
    defined($pid) or fail("cannot start validator: $!");
    if (!$pid) {
        open STDOUT, '>', '/dev/null' or die "$!\n";
        exec "$Bin/tmux-agents-chain-profile", '--validate-rows';
        die "cannot execute profile validator: $!\n";
    }
    local $SIG{PIPE} = 'IGNORE';
    my $written = print {$child} $rows;
    my $closed = close $child;
    $written && $closed or fail('agent validation failed');
}
my $command = shift @ARGV // '';
my %arity = (list => [0,0], show => [1,1], select => [0,1], save => [2,2],
             delete => [1,1], default => [0,0], 'default-set' => [1,1], 'default-clear' => [0,0]);
exists($arity{$command}) or fail('unknown catalog command');
@ARGV >= $arity{$command}[0] && @ARGV <= $arity{$command}[1] or fail('wrong number of arguments');
my $name = @ARGV ? name_ok($ARGV[0]) : undef;
my $writing = $command =~ /\A(?:save|delete|default-set|default-clear)\z/;
my $config = $ENV{XDG_CONFIG_HOME} || (($ENV{HOME} // fail('HOME is unset')) . '/.config');
my $dir = "$config/tmux-agents/chain-profiles";
my $input;
if ($command eq 'save') {
    if ($ARGV[1] eq '-') { binmode STDIN; local $/; $input = <STDIN> // '' }
    else { $input = read_bytes($ARGV[1]) }
    $input = canonical($input);
}
if (!-d $dir) {
    if ($writing) { make_path($dir) }
    elsif ($command eq 'list' || $command eq 'default' || ($command eq 'select' && !defined $name)) { exit 0 }
    else { fail('profile does not exist') }
}
# Lock the catalog directory itself: read commands never create a lock file.
# CLI writers never remove or replace this directory, so its inode is stable.
sysopen my $lock, $dir, O_RDONLY or fail("cannot open catalog: $!");
flock($lock, $writing ? LOCK_EX : LOCK_SH) or fail("cannot lock catalog: $!");
opendir my $dh, $dir or fail("cannot list catalog: $!");
my @names = map { s/\.tsv\z//r } grep { /\A[A-Za-z0-9][A-Za-z0-9._-]*\.tsv\z/ } readdir $dh;
closedir $dh or fail("cannot close catalog: $!");
sub exists_exact { my ($wanted) = @_; return scalar grep { $_ eq $wanted } @names }
sub definition {
    my ($wanted) = @_;
    exists_exact($wanted) or fail("profile '$wanted' does not exist (names are case-sensitive)");
    return canonical(read_bytes("$dir/$wanted.tsv"));
}
sub default_name {
    return undef unless -e "$dir/default";
    my $value = read_bytes("$dir/default");
    $value =~ s/\n\z//;
    return name_ok($value);
}
sub publish {
    my ($path, $bytes) = @_;
    my ($out, $tmp) = tempfile('.profile-XXXXXXXX', DIR => $dir, UNLINK => 1);
    binmode $out;
    print {$out} $bytes or fail("cannot write catalog: $!");
    close $out or fail("cannot close catalog: $!");
    rename $tmp, $path or fail("cannot publish catalog: $!");
}
my $output = '';
if ($command eq 'list') { $output = join '', map { "$_\n" } sort @names }
elsif ($command eq 'show') { $output = definition($name) }
elsif ($command eq 'select') {
    $name = default_name() unless defined $name;
    $output = "$name\n" . definition($name) if defined $name;
}
elsif ($command eq 'save') {
    for my $stored (@names) {
        lc($stored) ne lc($name) || $stored eq $name or fail("case-only collision with '$stored'");
    }
    validate($input);
    publish("$dir/$name.tsv", $input);
    $output = "$name\n";
}
elsif ($command eq 'delete') {
    exists_exact($name) or fail("profile '$name' does not exist");
    my $default = default_name();
    !defined($default) || $default ne $name or fail('cannot delete the default profile; clear or change the default first');
    unlink "$dir/$name.tsv" or fail("cannot delete profile: $!");
}
elsif ($command eq 'default') {
    my $default = default_name();
    $output = "$default\n" if defined $default;
}
elsif ($command eq 'default-set') {
    validate(definition($name));
    publish("$dir/default", "$name\n");
    $output = "$name\n";
}
elsif ($command eq 'default-clear') {
    !-e "$dir/default" || unlink "$dir/default" or fail("cannot clear default: $!");
}
print $output or fail("cannot write result: $!");

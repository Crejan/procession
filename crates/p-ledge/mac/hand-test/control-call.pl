#!/usr/bin/perl
# One command to pledge's control.sock, for the hand test of the VPN (../../doc/vpn-on-a-mac.md): the command that
# takes the certificate file has no command line of pledge's own yet (../../SPEC.md, section 7). It sends one line,
# as control.rs frames it ({"schema_version":1,"type":"command","ref":"1","name":NAME,"args":ARGS}), waits for the
# reply and prints it, one member to a line. It decides nothing and holds no secret.
#   perl hand-test/control-call.pl SOCKET vpn.certificate FILE      FILE is read, base64, and sent as {"file": ...}
#   perl hand-test/control-call.pl SOCKET NAME                      NAME takes no arguments
#   perl hand-test/control-call.pl --chain-pem CERTIFICATE.JSON     prints the person's certificate, held in vpn/certificate.json,
#                                                                   as PEM (a public certificate: no secret); no socket is used
# Prints `result: ok` and the members of `data`, or `result: error` and `error: CODE`. Exit code: 0 ok, 1 the command
# was refused, 2 no answer or no socket. The reply of a command that waits for the person (the trust of the site's root
# asks the login password) comes after their answer: it waits up to six minutes.
use strict;
use warnings;
use IO::Socket::UNIX;
use JSON::PP;
use MIME::Base64 qw(encode_base64 decode_base64);

if (@ARGV == 2 && $ARGV[0] eq '--chain-pem') {
    open(my $in, '<:raw', $ARGV[1]) or die "cannot read $ARGV[1]: $!\n";
    local $/;
    my $kept = JSON::PP->new->decode(<$in>);
    close $in;
    my $der = decode_base64($kept->{chain}[0] // die "no chain in $ARGV[1]\n");
    print "-----BEGIN CERTIFICATE-----\n", encode_base64($der), "-----END CERTIFICATE-----\n";
    exit 0;
}
my ($socket, $name, $file) = @ARGV;
die "usage: control-call.pl SOCKET NAME [FILE]\n" unless defined $socket && defined $name;
my %args;
if ($name eq 'vpn.certificate') {
    die "usage: control-call.pl SOCKET vpn.certificate FILE\n" unless defined $file;
    open(my $in, '<:raw', $file) or die "cannot read $file: $!\n";
    local $/;
    my $bytes = <$in>;
    close $in;
    die "$file is longer than the 16 KiB the command takes\n" if length($bytes) > 16 * 1024;
    $args{file} = encode_base64($bytes, '');
}
my $line = JSON::PP->new->canonical->encode({
    schema_version => 1, type => 'command', ref => '1', name => $name, args => (%args ? \%args : undef),
});
my $conn = IO::Socket::UNIX->new(Peer => $socket, Type => SOCK_STREAM) or do {
    print "result: no socket ($socket: $!)\n";
    exit 2;
};
print $conn "$line\n";
$conn->flush;
my $answer;
eval {
    local $SIG{ALRM} = sub { die "timeout\n" };
    alarm 360;
    $answer = <$conn>;
    alarm 0;
};
unless (defined $answer) {
    print "result: no answer\n";
    exit 2;
}
my $reply = eval { JSON::PP->new->decode($answer) };
unless (ref $reply eq 'HASH') {
    print "result: unreadable answer\n";
    exit 2;
}
if (($reply->{type} // '') eq 'error') {
    print "result: error\nerror: ", ($reply->{error} // '?'), "\n";
    exit 1;
}
my $ok = ($reply->{result} // '') eq 'ok';
print 'result: ', ($ok ? 'ok' : 'error'), "\n";
print 'error: ', ($reply->{error} // '?'), "\n" unless $ok;
my $data = $reply->{data};
if (ref $data eq 'HASH') {
    for my $key (sort keys %$data) {
        my $value = $data->{$key};
        if (ref $value eq 'ARRAY') {
            print "$key: $_\n" for map { ref $_ ? JSON::PP->new->canonical->encode($_) : $_ } @$value;
        } elsif (ref $value) {
            print "$key: ", JSON::PP->new->canonical->encode($value), "\n";
        } elsif (JSON::PP::is_bool($value)) {
            print "$key: ", ($value ? 'true' : 'false'), "\n";
        } else {
            print "$key: ", ($value // 'null'), "\n";
        }
    }
}
exit($ok ? 0 : 1);

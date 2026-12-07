# One look at an SSH agent socket for one key, for setup-run.sh: perl agent-ask.pl SOCKET BASE64-OF-THE-PUBLIC-KEY NAMESPACE
# Asks for the list of keys, then asks to sign an SSHSIG in NAMESPACE with that key, which is a request the agent can
# read; `ssh` asks to sign only with a key the list has, so it cannot show what is refused. Prints two lines:
#   listed yes|no
#   signed yes|no
# `signed no` is the agent's answer of failure. Exit code 1, with words on standard error, where there is no such answer.
use strict;
use warnings;
use IO::Socket::UNIX;
use MIME::Base64;

@ARGV == 3 or die "usage: agent-ask.pl SOCKET KEY NAMESPACE\n";
my ($path, $blob, $namespace) = ($ARGV[0], decode_base64($ARGV[1]), $ARGV[2]);
alarm 30;
my $agent = IO::Socket::UNIX->new(Peer => $path) or die "connect: $!\n";
binmode $agent;

sub string { return pack("N", length $_[0]) . $_[0] }

sub take {
    my ($length, $bytes) = ($_[0], "");
    while (length($bytes) < $length) {
        read($agent, $bytes, $length - length($bytes), length($bytes)) or die "the agent ended the connection\n";
    }
    return $bytes;
}

# exchange BODY: the body of the agent's answer.
sub exchange {
    print $agent string($_[0]) or die "send: $!\n";
    $agent->flush;
    my $length = unpack("N", take(4));
    $length > 0 && $length <= 262144 or die "an answer of $length bytes\n";
    return take($length);
}

my $list = exchange(chr(11));
ord($list) == 12 or die "no list of keys, message type " . ord($list) . "\n";
print index($list, string($blob)) >= 0 ? "listed yes\n" : "listed no\n";

my $data = "SSHSIG" . string($namespace) . string("") . string("sha512") . string("\0" x 64);
my $answer = exchange(chr(13) . string($blob) . string($data) . pack("N", 0));
if (ord($answer) == 5) { print "signed no\n" }
elsif (ord($answer) == 14) { print "signed yes\n" }
else { die "another answer, message type " . ord($answer) . "\n" }

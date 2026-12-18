#!/usr/bin/perl
# What the hand tests of a setup (setup-run.sh, vpn-run.sh) read of a site bundle, so that the operator types none of it:
# whom it is for, the broker, whether it has a VPN and a backup, and the fingerprints as pledge's window shows them. One
# "name value" to a line. It reads the document without the one-time code, so it vouches for nothing: pledge checks the
# bundle under the code, and the person compares what the window shows. It reads the one file it is given and opens no
# socket. A value that holds anything but letters, digits and . _ : @ + / = - and blanks ends it.
#   perl hand-test/bundle-facts.pl BUNDLE
use strict;
use warnings;
use JSON::PP;
use MIME::Base64 qw(encode_base64 decode_base64);
use Digest::SHA qw(sha256);

die "usage: bundle-facts.pl BUNDLE\n" unless @ARGV == 1;
open(my $in, '<:raw', $ARGV[0]) or die "cannot read $ARGV[0]: $!\n";
local $/;
my $envelope = JSON::PP->new->decode(<$in>);
close $in;
my $doc = JSON::PP->new->utf8->decode(decode_base64($envelope->{doc} // die "no site bundle: $ARGV[0]\n"));
die "no site bundle: $ARGV[0]\n" unless ($doc->{type} // '') eq 'pledge-setup';

sub fact {
  my ($name, $value) = @_;
  die "$ARGV[0]: $name is not there\n" unless defined $value && length $value;
  die "$ARGV[0]: $name holds what this script does not print\n" unless $value =~ m{\A[A-Za-z0-9._:\@+/= -]+\z};
  print "$name $value\n";
}
# The SHA-256 of a PEM certificate's bytes, as pledge shows it: pairs of capital hex digits with colons.
sub of_certificate {
  my ($pem) = @_;
  my ($body) = ($pem // '') =~ /-----BEGIN CERTIFICATE-----(.*?)-----END CERTIFICATE-----/s or return undef;
  return join ':', map { sprintf '%02X', $_ } unpack 'C*', sha256(decode_base64($body));
}
# A key line's fingerprint as ssh-keygen -l prints it.
sub of_key {
  my ($line) = @_;
  my (undef, $blob) = split ' ', $line // '';
  return undef unless defined $blob;
  my $digest = encode_base64(sha256(decode_base64($blob)), '');
  $digest =~ s/=+\z//;
  return "SHA256:$digest";
}

fact('site', $doc->{site});
fact('person', $doc->{person});
fact('expires', $doc->{expires});
fact('broker', $doc->{broker}{address});
fact('server_name', $doc->{broker}{server_name});
fact('tls_root', of_certificate($doc->{tls_root}));
fact('approvals_ca', of_key($doc->{approvals_ca}));
fact('ssh_ca', of_key($doc->{ssh_ca}));
if (my $vpn = $doc->{vpn}) {
  fact('vpn_domain', $vpn->{domain});
  fact('vpn_key_exchange', $vpn->{key_exchange} // 'classical');
  fact('vpn_client_ca', of_certificate($vpn->{client_ca}));
}
if (my $backup = $doc->{backup}) {
  fact('backup_login', "$backup->{user} on $backup->{host}");
  fact('backup_host_key', of_key($backup->{host_key}));
}

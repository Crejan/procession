#!/usr/bin/perl
# The one thing of the hand test of the VPN (../../doc/vpn-on-a-mac.md) that no command line of pledge's does: it prints
# the person's certificate, held in vpn/certificate.json (the first of its chain, DER in base64), as PEM, so that
# `openssl x509` can show its fingerprint. A public certificate: no secret. It reads the one file it is given and
# opens no socket.
#   perl hand-test/chain-pem.pl CERTIFICATE.JSON
use strict;
use warnings;
use JSON::PP;
use MIME::Base64 qw(encode_base64 decode_base64);

die "usage: chain-pem.pl CERTIFICATE.JSON\n" unless @ARGV == 1;
open(my $in, '<:raw', $ARGV[0]) or die "cannot read $ARGV[0]: $!\n";
local $/;
my $kept = JSON::PP->new->decode(<$in>);
close $in;
my $der = decode_base64($kept->{chain}[0] // die "no chain in $ARGV[0]\n");
print "-----BEGIN CERTIFICATE-----\n", encode_base64($der), "-----END CERTIFICATE-----\n";

# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: AGPL-3.0-or-later
# Skein's own patches to the pinned wmediumd fork (ADR-087), applied in this order. Each is a commit on
# top of the pin (version.nix), exported with `git format-patch`; once merged here it is offered to the
# fork (`upstream`), and a bump drops the patches the fork has taken.
{
  patches = [
    {
      file = "0001-wserver-add-a-one-way-SNR-update.patch";
      issue = 199;
      purpose = "ONE_WAY_SNR_UPDATE: the SNR of one direction of a link (08 §2.3)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/22";
    }
    {
      file = "0002-per-complete-the-free-distances-drop-the-unused-4-5-.patch";
      issue = 198;
      purpose = "the free distance of the 5/6 code, which per() read past its array; the dead 4/5 code dropped";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/23";
    }
    {
      file = "0003-Use-the-HT-and-VHT-rate-of-each-attempt.patch";
      issue = 198;
      purpose = "HT/VHT rates: error probability, airtime and receive rate per MCS, SNR over 20 MHz (08 §2.2)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/23";
    }
    {
      file = "0004-Apply-the-link-to-unicast-management-frames.patch";
      issue = 205;
      purpose = "unicast management frames get ACKs, retries and the link's error probability (08 §2.3)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/24";
    }
    {
      file = "0005-Zero-new-stations.patch";
      issue = 209;
      purpose = "stations start zeroed: path-loss SNRs no longer read an uninitialised frequency (08 §2.3)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/25";
    }
    {
      file = "0006-Send-a-record-of-each-frame-to-a-Unix-socket.patch";
      issue = 38;
      purpose = "frame records (-f): each frame's start, attempts and first bytes, for airtime accounting (08 §2.6)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/26";
    }
    {
      file = "0007-Raise-the-netlink-receive-buffer-without-auto-ACK.patch";
      issue = 381;
      purpose = "hwsim's socket: a 16 MiB receive buffer and no auto-ACK, so no frame is lost before the medium (08 §2.3)";
      upstream = "https://github.com/ramonfontes/wmediumd/pull/27";
    }
    {
      file = "0008-Schedule-each-try-on-the-medium-when-it-starts.patch";
      issue = 408;
      purpose = "each try decided when it starts; a retry's backoff its sender's own (08 §2.3, ADR-136)";
      # Offered to the fork once merged here.
      upstream = null;
    }
    {
      file = "0009-Queue-a-station-s-frames-per-destination.patch";
      issue = 455;
      purpose = "a queue per destination: a dead neighbour's frames don't hold the others (08 §2.3, ADR-159)";
      # Offered to the fork once merged here.
      upstream = null;
    }
    {
      file = "0010-Back-off-after-each-frame-before-a-station-s-next-one.patch";
      issue = 456;
      purpose = "a backoff after each frame: a backlog doesn't always win the medium (08 §2.3, ADR-163)";
      # Offered to the fork once merged here.
      upstream = null;
    }
    {
      file = "0011-Lose-a-gray-link-s-unicast-data-frames-never-acknowl.patch";
      issue = 685;
      purpose = "ONE_WAY_GRAY_UPDATE: a gray direction loses every try of its unicast data frames (08 §2.3, ADR-204)";
      # Offered to the fork once merged here.
      upstream = null;
    }
  ];
}

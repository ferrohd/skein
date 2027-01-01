# NixOS options (`skein.*`)

Generated from the modules by `nix/checks/options-doc.nix` (ADR-221 item 7); `nix run .#update-fixtures` rewrites
it and `checks.rust-fixtures` fails while it differs. Edit the options' declarations, not this file. What the options
are for: 07 §4; the regulatory profile data: 05 §2.1.

## skein\.enable



Whether to enable the Skein MANET node\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.batman\.enable



Whether to enable the pinned batman-adv module and batctl (04 §5)\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```

*Declared by:*
 - [nix/modules/batman-adv\.nix](../../nix/modules/batman-adv.nix)



## skein\.batman\.batctlPackage

The batctl package to use\.



*Type:*
package



*Default:*

```nix
skeinPkgs.batctl
```

*Declared by:*
 - [nix/modules/batman-adv\.nix](../../nix/modules/batman-adv.nix)



## skein\.batman\.elpIntervalMs\.mesh24



ELP interval on mesh24 in ms; default from the profile (05 §2\.1)\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
config.skein.profile.data.batman.elpIntervalMs.mesh24
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.batman\.elpIntervalMs\.mesh5



ELP interval on mesh5 in ms; default from the profile (05 §2\.1)\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
config.skein.profile.data.batman.elpIntervalMs.mesh5
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.batman\.fastRepair



Load the fast-repair patch behaviour (ADR-038 Part A)\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.batman\.modulePackage



The pinned out-of-tree batman-adv module (07 §5\.2), built for the booted kernel\.



*Type:*
package



*Default:*

```nix
skeinPkgs.batmanAdvFor config.boot.kernelPackages
```

*Declared by:*
 - [nix/modules/batman-adv\.nix](../../nix/modules/batman-adv.nix)



## skein\.batman\.origIntervalMs



OGM interval in ms (04 §5); default from the profile (05 §2\.1)\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
config.skein.profile.data.batman.origIntervalMs
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.cot\.tcpPort



CoT TCP streaming port on the service IP (ADR-065)\.



*Type:*
16 bit unsigned integer; between 0 and 65535 (both inclusive)



*Default:*

```nix
8087
```

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.gateway\.health\.failures



Consecutive failures before the gateway is withdrawn\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
3
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.gateway\.health\.intervalS



Uplink health check interval in seconds\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
5
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.gateway\.health\.successes



Consecutive successes before the gateway is restored\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
3
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.gateway\.uplink\.interface



WAN interface (skein\.settings\.gateway\.uplink_enabled)\.



*Type:*
Linux network interface name (1–15 bytes; not \. or \.\.; no /, : or whitespace)



*Default:*

```nix
"eth0"
```

*Declared by:*
 - [nix/modules/skein/network\.nix](../../nix/modules/skein/network.nix)



## skein\.gossip\.hmac



Whole-packet HMAC on gossip (ADR-060); disabled only in ham profiles (L5)\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.hwsim\.enable



Whether to enable the simulator’s patched mac80211_hwsim (ADR-088)\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```

*Declared by:*
 - [nix/modules/mac80211-hwsim\.nix](../../nix/modules/mac80211-hwsim.nix)



## skein\.hwsim\.modulePackage



The simulator’s patched mac80211_hwsim (ADR-088), built for the booted kernel\.



*Type:*
package



*Default:*

```nix
skeinPkgs.hwsimFor config.boot.kernelPackages
```

*Declared by:*
 - [nix/modules/mac80211-hwsim\.nix](../../nix/modules/mac80211-hwsim.nix)



## skein\.kernel\.enable



Whether to enable linux-skein (07 §5\.1) as the booted kernel\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```

*Declared by:*
 - [nix/modules/linux-skein\.nix](../../nix/modules/linux-skein.nix)



## skein\.kernel\.cfg80211Package



Skein’s cfg80211 (ADR-109, ADR-131, ADR-160), built for the booted kernel\.



*Type:*
package



*Default:*

```nix
skeinPkgs.cfg80211For config.boot.kernelPackages
```

*Declared by:*
 - [nix/modules/linux-skein\.nix](../../nix/modules/linux-skein.nix)



## skein\.platform



Hardware platform (07 §1); selects the platform module\.



*Type:*
one of “sim”, “x86-bench”, “evk”, “carrier-reva”

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.profile\.data



Data of the selected profile (skein\.settings\.node\.profile)\. Read-only and sealed like skein\.profiles\.



*Type:*
submodule *(read only)*

*Declared by:*
 - [nix/modules/skein/profiles\.nix](../../nix/modules/skein/profiles.nix)



## skein\.profiles



Regulatory profiles shipped in the image (05)\. Read-only and sealed: declared and defined once, here (ADR-085, ADR-122)\. Every one is checked at build time\.



*Type:*
submodule *(read only)*

*Declared by:*
 - [nix/modules/skein/profiles\.nix](../../nix/modules/skein/profiles.nix)



## skein\.radios\.wifi\.card



Wi-Fi card; selects the driver quirk module\. aw7916-npd is the provisional reference until WPR\.1 (ADR-061)\.



*Type:*
one of “aw7916-npd”, “aw7916-aed”, “aw7990-npd”, “aw7990-aed”, “wle7002e25”



*Default:*

```nix
"aw7916-npd"
```

*Declared by:*
 - [nix/modules/skein/radios\.nix](../../nix/modules/skein/radios.nix)



## skein\.services\.containers\.enable



Run containers on this node\. Its unit arrives with A5\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.cotd\.enable



Run cotd on this node\. Its unit arrives with A1\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.dashboard\.enable



Run dashboard on this node\. Its unit arrives with S7\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.eudd\.enable



Run eudd on this node\. Its unit arrives with A4\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.gossipd\.enable



Run gossipd on this node\. Its unit arrives with S4\.02; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.linkd\.enable



Run linkd on this node\. Its unit arrives with S4\.07; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.mediamtx\.enable



Run mediamtx on this node\. Its unit arrives with A3\.03; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.pttd\.enable



Run pttd on this node\. Its unit arrives with A2\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.radiod\.enable



Run radiod on this node\. Its unit arrives with S3\.01m; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.umurmur\.enable



Run umurmur on this node\. Its unit arrives with A2\.07; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.services\.videod\.enable



Run videod on this node\. Its unit arrives with A3\.01; until then nothing runs\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/services\.nix](../../nix/modules/skein/services.nix)



## skein\.settings\.audio\.accessory_power



3\.3 V accessory power on the NATO 6-pin connector (ADR-066), off by default (ADR-070 D4)\.



*Type:*
boolean



*Default:*

```nix
false
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.cot\.format



CoT mesh format (TAK protobuf; per-node switch to XML)\.



*Type:*
one of “protobuf”, “xml”



*Default:*

```nix
"protobuf"
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.eud\.default_route



false: DHCP without options 3/6; true: option 3 only, EUD internet via the selected gateway\.



*Type:*
boolean



*Default:*

```nix
false
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.eud\.nmea



NMEA GGA+RMC to an Android EUD on UDP 4349 (ADR-070 D5)\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.gateway\.bandwidth



Bandwidth advertised by batman gw_mode server\.



*Type:*
string



*Default:*

```nix
"10mbit/10mbit"
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.gateway\.health_targets



Two ping targets, set per deployment (07 §7\.6)\.



*Type:*
list of string



*Default:*

```nix
[ ]
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.gateway\.uplink_enabled



Use the Ethernet port as WAN (DHCP client, NAT, batman gw_mode server); eth0 is never bridged\.



*Type:*
boolean



*Default:*

```nix
false
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.node\.id



Node ID N (10\.73\.N\.x)\. null: not written; set at provisioning in node\.toml, and no band runs without one (ADR-079)\.



*Type:*
null or integer between 1 and 254 (both inclusive)



*Default:*

```nix
null
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.node\.mounting



Mounting class (ADR-055)\. null: not written; mesh5 stays down until the operator sets it\.



*Type:*
null or one of “ground”, “uas”



*Default:*

```nix
null
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.node\.profile



Regulatory profile (05)\. Only etsi in v1; fcc and ham-us arrive with L5\.



*Type:*
value “etsi” (singular enum)



*Default:*

```nix
"etsi"
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.qos\.bulk_cap_mbps



Bulk (CS1) ingress policer in Mb/s (04)\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
2
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.qos\.video_cap_mbps



Video ingress policer in Mb/s (04)\.



*Type:*
positive integer, meaning >0



*Default:*

```nix
5
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh24\.enabled



Run the 2\.4 GHz (mesh24) mesh interface\. Image-only: node\.toml cannot set it (ADR-077)\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh24\.antenna_gain_dbi



Antenna gain in dBi (≥ 0; bundled antennas, 07 §4)\.



*Type:*
floating point number



*Default:*

```nix
5.0
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh24\.feed_loss_db



Feed-line loss in dB (≥ 0; values above 3 dB count as 3 dB, ADR-060)\.



*Type:*
floating point number



*Default:*

```nix
0.0
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh5\.enabled



Run the 5 GHz DFS (mesh5) mesh interface\. Image-only: node\.toml cannot set it (ADR-077)\.



*Type:*
boolean



*Default:*

```nix
true
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh5\.antenna_gain_dbi



Antenna gain in dBi (≥ 0; bundled antennas, 07 §4)\.



*Type:*
floating point number



*Default:*

```nix
5.0
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.radio\.mesh5\.feed_loss_db



Feed-line loss in dB (≥ 0; values above 3 dB count as 3 dB, ADR-060)\.



*Type:*
floating point number



*Default:*

```nix
0.0
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.settings\.video\.high_mode



HQ rendition per source, both 3 Mb/s; LQ is fixed (ADR-064)\.



*Type:*
one of “1080p30”, “720p60”



*Default:*

```nix
"1080p30"
```

*Declared by:*
 - [nix/modules/skein/settings\.nix](../../nix/modules/skein/settings.nix)



## skein\.simhost\.enable



Whether to enable simhost, the machine the simulator runs on (08 §2\.1)\.



*Type:*
boolean



*Default:*

```nix
false
```



*Example:*

```nix
true
```

*Declared by:*
 - [nix/modules/simhost\.nix](../../nix/modules/simhost.nix)



## skein\.simhost\.package



The skein-sim package to use\.



*Type:*
null or package



*Default:*

```nix
skeinPkgs.rust.packages.skein-sim
```

*Declared by:*
 - [nix/modules/simhost\.nix](../../nix/modules/simhost.nix)



## skein\.simhost\.nodeSystem



The NixOS system every node container boots (ADR-090, ADR-098): the ` sim-node ` system’s
` config.system.build.toplevel `\. Linked at /etc/skein-sim/node-system, where ` skein-sim run `
reads it, and kept in simhost’s closure so no garbage collection removes it during a run\.
` skein-sim run ` refuses to start without it\.



*Type:*
null or package



*Default:*

```nix
null
```

*Declared by:*
 - [nix/modules/simhost\.nix](../../nix/modules/simhost.nix)



## skein\.simhost\.radios



Radios mac80211_hwsim creates when it loads\. skein-sim creates each scenario’s radios at run
time (ADR-090), so simhost needs none; VM tests that run without skein-sim set it\.



*Type:*
unsigned integer, meaning >=0



*Default:*

```nix
0
```

*Declared by:*
 - [nix/modules/simhost\.nix](../../nix/modules/simhost.nix)



## skein\.simhost\.wmediumd\.package



The wmediumd package to use\.



*Type:*
package



*Default:*

```nix
skeinPkgs.wmediumd
```

*Declared by:*
 - [nix/modules/simhost\.nix](../../nix/modules/simhost.nix)



## skein\.ssh\.authorizedKeys



Public keys allowed to log in as skein\.ssh\.user\.



*Type:*
list of (optionally newline-terminated) single-line string



*Default:*

```nix
[ ]
```

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.ssh\.user



Dedicated SSH login (ADR-071): key-only, wheel with passwordless sudo; root cannot log in over SSH\.



*Type:*
string matching the pattern \[a-z_]\[a-z0-9_-]\*



*Default:*

```nix
"admin"
```

*Declared by:*
 - [nix/modules/skein](../../nix/modules/skein)



## skein\.staticMesh\.enable



The temporary static mesh of a simulator node, until skein-radiod (ADR-100)\.



*Type:*
boolean



*Default:*

```nix
config.skein.enable && config.skein.platform == "sim"
```

*Declared by:*
 - [nix/modules/skein/platform/sim-static-mesh\.nix](../../nix/modules/skein/platform/sim-static-mesh.nix)



## skein\.staticMesh\.package



The skein-static-mesh package to use\.



*Type:*
package



*Default:*

```nix
skeinPkgs.rust.packages.skein-static-mesh
```

*Declared by:*
 - [nix/modules/skein/platform/sim-static-mesh\.nix](../../nix/modules/skein/platform/sim-static-mesh.nix)



## skein\.staticMesh\.debug



Runs each band’s wpa_supplicant with ` -dd -t `: its debug log, with message dumps and timestamps,
into the journal, unthrottled, to investigate peering in the simulator (\#278)\. Without ` -K `, so
keys and the passphrase stay out of it\. Sim nodes only\.



*Type:*
boolean



*Default:*

```nix
false
```

*Declared by:*
 - [nix/modules/skein/platform/sim-static-mesh\.nix](../../nix/modules/skein/platform/sim-static-mesh.nix)



## skein\.wpaSupplicant\.package



The wpa-supplicant package to use\.



*Type:*
package



*Default:*

```nix
skeinPkgs.wpa-supplicant
```

*Declared by:*
 - [nix/modules/skein/radios\.nix](../../nix/modules/skein/radios.nix)



# Workbench networking tools

Open **Tools (F7) → Networking**, then pick a tool from the second row. Switching tools stops active monitors and speed tests. Session histories stay in memory. New monitoring sessions start with empty histories.

## Live views

- **Quick info** lists interfaces, MAC and IP addresses, MTU, the IPv4 gateway, DNS servers and available Wi-Fi link information. Click an IP to copy it. **Ask router** tries NAT-PMP and then UPnP for the WAN IPv4 address. An upstream NAT can make the public address different. The tool does not contact a public IP service.
- **Health** compares gateway round trips, a DNS query through the system resolver and an optional endpoint. DNS timings include cached answers and may read zero milliseconds. The traffic chart uses the selected interface. The Wi-Fi signal chart appears if the default interface has an active wireless link and is selected.
- **Blip** plots each reply as a dot. Put the gateway in one field and a remote target in the other. Start with a quiet link, then transfer data and watch latency. The bufferbloat estimate compares median latency above and below the selected send-plus-receive threshold. It needs three replies in each group. Other sources of latency can affect the estimate.
- **Ping** shows individual replies as bars, with the mean and one standard deviation on either side. Red lines mark missed probes. Window statistics cover the displayed time span. Session totals, peak latency, longest reply gap and the last 32 misses survive changes to the window.
- **Traffic** shows per-interface send and receive rates in megabits per second, plus cumulative byte, packet, error and drop counters. Gaps indicate missing samples or a counter reset.

![Ping monitor on loopback](assets/network-ping.png)

Ping and Blip accept a single host or IP per field for ICMP and an explicit HTTP or HTTPS URL for HEAD requests. An empty primary field uses the gateway shown in the field. A received HTTP status counts as a response, including error statuses. A missed HTTP request need not imply packet loss. There is at most one outstanding request per target. The interval is a lower bound, adjustable from 10 to 2,000 ms. Choose endpoints you control or have permission to test. Start sends probes, Stop freezes the display. The interface picker changes the counters being observed. The operating system routes the probes.

The native Rust graphs draw on the interaction ideas in [Blip](https://github.com/apenwarr/blip) and [cnping](https://github.com/cntools/cnping). The workbench uses Linux ping datagrams and a Rust HTTP client. HTTP remains available if the current account lacks ICMP permission.

## Inspection and utilities

- **Connections** shows local TCP and UDP sockets, queues and visible owners. Filter by address, port, process or PID. Pause for a stable snapshot. Click a cell to copy it. Linux can hide other users’ process details.
- **DNS** looks up A, AAAA, CNAME, MX, NS, TXT, SOA, PTR, SRV and CAA records. Enter an IP for PTR. Leave the resolver blank for system defaults, or supply a resolver IP.
- **Calculators** provides IPv4 and IPv6 subnet information, bandwidth conversions, ideal transfer time and bandwidth-delay product.
- **Wake-on-LAN** sends one UDP magic packet on port 9. Choose a subnet or specify its broadcast address. The device must have wake support enabled. Successful sending does not confirm the machine woke up.

## LAN speed

The tool stays disabled until the active config.toml has a numeric IP and port. Add the keys inside the existing workbench section and reopen the workbench. Replace the example values with your own.

```toml
[workbench]
lan_speed_target = "192.0.2.10:5201"
# lan_speed_ssh = "my-lan-host"
```

With only the target set, the remote machine must already be running an iperf3 server. With an SSH alias set, the tool starts a single-client listener bound to the configured address for each run. The alias must point at that machine with a trusted host key and noninteractive login. The listener exits after one test and has an 18-second timeout. No persistent service is installed. A test runs TCP for five seconds in the selected direction and can saturate the link.

## Local dependencies

Run as a regular user. The relevant tools use iproute2 (ip and ss), getent for hostname resolution, dig for DNS, resolvectl with a resolv.conf fallback for server information, iw for wireless details, and optionally upnpc for WAN discovery. LAN speed uses iperf3 on both ends and optionally ssh on the client and timeout on the server. No external measurement API or service account is required.

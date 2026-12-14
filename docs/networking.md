# Workbench networking tools

Press **F7** for **Networking** and choose a tool from the second row. You can also use **Ctrl+K** to find a task such as “packet loss” or “subnet”. Switching tools stops active monitors and speed tests. Session histories stay in memory. New monitoring sessions start with empty histories.

## Live views

Quick info, Health and Latency sample traffic every 100 ms using read-only Linux
rtnetlink counters. Rates use actual elapsed time. Interface addresses, routes,
DNS and Wi-Fi details refresh every five seconds.

- **Quick info** lists interfaces, MAC and IP addresses, MTU, the IPv4 gateway, DNS servers and available Wi-Fi link information. Click an IP to copy it. WAN IPv4 automatically queries the router via NAT-PMP and then UPnP. Hover over the value for the NAT caveat or failure details. **Refresh** repeats the check. The header shows the negotiated rate and the fastest mode supported by the local adapter. Advertised modes, the cable and the peer can limit the negotiated rate. A dash indicates an unavailable rate. DOWN and LOWERLAYERDOWN interfaces hide the live chart and retain their maximum speed and expandable counters. UNKNOWN interfaces keep the chart because they can carry traffic. The tool does not contact a public IP service.
- **Health** compares gateway round trips, a DNS query through the system resolver and an optional endpoint. DNS timings include cached answers and may read zero milliseconds. The upper chart runs independently of Start and Stop and sums all non-loopback interfaces. Traffic crossing both physical and virtual interfaces can be counted twice. The Wi-Fi signal chart appears if the default interface has an active wireless link and is selected.
- **Latency** plots each reply as a dot. Put the gateway in one field and a remote target in the other. Start with a quiet link, then transfer data and watch latency. The bufferbloat estimate compares median latency above and below the selected send-plus-receive threshold. It needs three replies in each group. Other sources of latency can affect the estimate.
- **Ping** shows individual replies as adjacent gray bars sized to the actual sampling intervals, with the mean and one standard deviation on either side. Red bars mark missed probes. Window statistics cover the displayed time span. Session totals, loss percentage, peak latency, longest reply gap and the last 32 misses survive changes to the window.

![Ping monitor on loopback](assets/network-ping.png)

Ping and Latency accept a single host or IP per field for ICMP and an explicit HTTP or HTTPS URL for HEAD requests. An empty primary field uses the gateway shown in the field. A received HTTP status counts as a response, including error statuses. A missed HTTP request need not imply packet loss. There is at most one outstanding request per target. The interval is a lower bound, adjustable from 10 to 2,000 ms. Choose endpoints you control or have permission to test. Start sends probes, Stop freezes the display. The interface picker changes the counters being observed. The operating system routes the probes.

The native Rust graphs draw on the interaction ideas in [Blip](https://github.com/apenwarr/blip) and [cnping](https://github.com/cntools/cnping). The workbench uses Linux ping datagrams and a Rust HTTP client. HTTP remains available if the current account lacks ICMP permission.

## Inspection and utilities

- **Connections** shows local TCP and UDP sockets, queues and visible owners. Filter by address, port, process or PID. Pause for a stable snapshot. Click a cell to copy it. Linux can hide other users’ process details.
- **DNS** requests A and AAAA together by default. Choose a single type for A, AAAA, CNAME, MX, NS, TXT, SOA, PTR, SRV, CAA, HTTPS or SVCB. Enter an IP for PTR. The native client uses nameservers from `/etc/resolv.conf` or your resolver IP, retrying truncated UDP replies over TCP. Click a cell to copy it or use **Copy table** for tab-separated answers.
- **Calculators** provides subnet and transfer calculations side by side.
- **Wake-on-LAN** sends a magic packet to a device on a local network.

![DNS lookup for example.com](assets/network-dns.png)

## Calculators

Enter an IPv4 or IPv6 network or use **From interface**. The prefix slider and presets update the network and host bits, address range and count. Click a result to copy it.

Set the file size and transfer speed. **Link presets** includes negotiated rates when available. Select a comparison speed to use it for the transfer estimate and bandwidth-delay product. Hover over the in-flight amount for the exact byte count. Actual transfers also depend on protocol overhead and storage performance.

![Subnet and transfer calculators](assets/network-calculators.png)

## Wake-on-LAN

**Local suggestions** combines the existing IPv4 neighbor cache with literal Host and HostName entries in `~/.ssh/config`. Only addresses on connected broadcast subnets are suggested. The workbench does not run SSH commands, expand Include or Match rules, resolve hostnames or scan the LAN. A sleeping device may have no cached MAC. Check the wired MAC before saving, especially after DHCP changes.

Select a suggestion or enter a MAC manually. Choose the network and confirm the broadcast address and UDP port (9 by default). **Save device** adds the entry to `$XDG_CONFIG_HOME/little-screen-clip/wake-devices.json`, normally under `~/.config`. Select a saved row to edit or remove it. Only **Wake** or **Wake device** sends a packet.

The last eight attempts stay in memory. Optional ping checks run for up to 30 seconds after sending. A reply confirms reachability. A device can be awake and block ping. Remote wake over Tailscale needs a [sender on the target LAN](https://tailscale.com/blog/wake-on-lan-tailscale-upsnap).

![Wake-on-LAN with example devices](assets/network-wake.png)

## LAN speed

The tool stays disabled until the active config.toml has a numeric IP and port. Add the keys inside the existing workbench section and reopen the workbench. Replace the example values with your own.

```toml
[workbench]
lan_speed_target = "192.0.2.10:5201"
# lan_speed_ssh = "my-lan-host"
```

With only the target set, the remote machine must already be running an iperf3 server. With an SSH alias set, the tool starts a single-client listener bound to the configured address for each direction. The alias must point at that machine with a trusted host key and noninteractive login. The listener exits after one test and has an 18-second timeout. No persistent service is installed. Opening the configured tab automatically runs two five-second TCP tests in sequence and displays the results side by side. This can saturate the link. Use **Stop** to end the run early or **Test again** to repeat both directions.

## Local dependencies

Run as a regular user. The relevant tools use iproute2 (ip and ss), getent for hostname resolution, resolvectl with a resolv.conf fallback for server information, iw for wireless details, ethtool for link speeds, and optionally upnpc for WAN discovery. LAN speed uses iperf3 on both ends and optionally ssh on the client and timeout on the server. No external measurement API or service account is required.

## Requests and discovery

- **HTTP** shows the response status, headers, timing and a bounded preview. Redirects are left for you to inspect.
- **TLS** shows the server certificate chain and expiry. Include a port to inspect a service on a port other than 443.
- **URL** parses an address locally. Switch between decoded and encoded views to inspect repeated query keys and escaped values.
- **Services** listens for local DNS-SD advertisements for six seconds. Filter by name, service, host, port or address. Stop keeps the latest results. A quiet network or blocked multicast can produce an empty list.
- **Events** keeps the latest 500 observations in memory. Choose **Changes only** to hide the initial snapshot. Clearing the log preserves the comparison baseline. **Undo clear** restores earlier rows behind new arrivals.
- **Wi-Fi** remains a visible placeholder until adapter testing.

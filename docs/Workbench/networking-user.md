# Networking

Press **F7**. Look at the interface or target before reading a chart. A blank connection list or a failed probe here reflects the isolated example. In the desktop app, these tools use your machine’s network and installed helpers. See the [networking guide](../networking-user.md) for setup and measurement details.

## Quick info

Select an interface and read its addresses, hardware address, MTU and reported link speed together. The traffic counters show actual activity. Compare them with the negotiated speed when deciding which link you are using.

![Quick info in the Networking section](screen:tool-quick-info)

## Health

Compare the gateway, DNS and optional endpoint readings. Look for changes that affect only one series. A slow name lookup and a slow reply from the gateway point to different parts of the connection.

![Health in the Networking section](screen:tool-health)

## Latency

Each dot is a reply. Compare gateway and remote response times at rest, then during a transfer. A wider vertical spread means reply times vary more.

![Latency in the Networking section](screen:tool-latency)

## Ping

Read the height of a bar for the round-trip time and its width for the sampling interval. Compare individual replies with the mean and the band around it. Check missing replies separately.

![Ping in the Networking section](screen:tool-ping)

## Connections

Pause the table to keep rows still. Filter by process, protocol, address or port. Read the local and peer endpoints together with the socket state and queue sizes.

![Connections in the Networking section](screen:tool-connections)

## DNS

Choose the record type and resolver before looking up a name. The combined address query returns IPv4 and IPv6 records. With a numeric address the same control switches to a reverse lookup.

![DNS in the Networking section](screen:tool-dns)

## LAN speed

This test uses a configured iperf3 server. Compare upload and download separately, using the same pair of hosts. See [LAN speed setup](../networking-user.md#lan-speed) for the server options.

![LAN speed in the Networking section](screen:tool-lan-speed)

## Calculators

Move the prefix slider and compare the network bits with the address range. In the transfer calculator, keep the file size fixed and change the link rate. Check whether the units are bits or bytes.

![Calculators in the Networking section](screen:tool-calculators)

## Wake-on-LAN

Choose a saved device or enter its MAC address. Verify the interface, broadcast address and port before sending from the desktop. A sent packet alone gives no confirmation that the device started.

![Wake-on-LAN in the Networking section](screen:tool-wake-on-lan)

## HTTP

Review the method, address and request data before sending. The result separates response status, headers, elapsed time and a limited preview of the body. Inspect a redirect’s destination in the headers.

![HTTP in the Networking section](screen:tool-http)

## TLS

Enter the service name and port to inspect the returned certificate chain. Read the subject, issuer and expiry for each certificate separately.

![TLS in the Networking section](screen:tool-tls)

## URL

Paste a web address and compare the encoded and decoded views. Try `https://example.org/?stop=Blue%20Pier&stop=Cove` to see a space and two values for the same query key.

![URL in the Networking section](screen:tool-url)

## Services

Start a short listen for local service announcements. Filter by service, host or port. Stopping preserves the latest results. An empty table means no matching advertisements arrived during that interval.

![Services in the Networking section](screen:tool-services)

## Events

The initial rows describe the starting state. Choose **Changes only** to focus on later interface, route or DNS changes. **Undo clear** brings older rows back behind new arrivals.

![Events in the Networking section](screen:tool-events)

## Wi-Fi

This tab is reserved for wireless diagnostics. **Quick info** already shows available link information for wireless interfaces.

![Wi-Fi in the Networking section](screen:tool-wi-fi)

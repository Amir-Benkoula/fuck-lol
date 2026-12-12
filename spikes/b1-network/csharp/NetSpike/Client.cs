// Owns the non-blocking UDP socket around a ClientSession. Stays within C# 9 and netstandard2.1.

using System;
using System.Net;
using System.Net.Sockets;

namespace NetSpike
{
    public sealed class Client : IDisposable
    {
        /// <summary>After this many receive errors in a row, this tick stops draining.</summary>
        const int MaxRecvErrorsInARow = 64;

        readonly Socket socket;
        readonly byte[] rx = new byte[65536]; // 64 KiB: an oversized datagram is read whole and dropped by the size check

        public ClientSession Session { get; }
        public IPEndPoint LocalEndPoint => (IPEndPoint)socket.LocalEndPoint;

        /// <summary>Binds port 0 and connects a non-blocking socket. Nothing is sent until the first Tick.</summary>
        public Client(IPEndPoint server, uint inputs, string playerName = "player")
        {
            socket = new Socket(server.AddressFamily, SocketType.Dgram, ProtocolType.Udp);
            socket.Bind(new IPEndPoint(server.AddressFamily == AddressFamily.InterNetworkV6 ? IPAddress.IPv6Any : IPAddress.Any, 0));
            socket.Connect(server);
            socket.Blocking = false;
            Session = new ClientSession(inputs, playerName, Send);
        }

        bool Send(byte[] bytes)
        {
            try { return socket.Send(bytes) == bytes.Length; }
            catch (SocketException) { return false; } // includes a send that would block
        }

        /// <summary>Reads what arrived, checks the timeout, creates this tick's input, then sends one datagram.
        /// With silent set it reads and checks the timeout only. now is time since start on a monotonic clock.</summary>
        public void Tick(TimeSpan now, bool silent = false)
        {
            var s = Session;
            if (s.IsDisconnected) return;
            s.BeginTick(now);
            int errorsInARow = 0;
            // Poll first, so an empty socket costs no exception.
            while (!s.IsDisconnected && socket.Poll(0, SelectMode.SelectRead))
            {
                try
                {
                    int n = socket.Receive(rx);
                    errorsInARow = 0;
                    s.Receive(rx, n, now);
                }
                catch (SocketException)
                {
                    s.Report.RecvErrors++;
                    if (++errorsInARow >= MaxRecvErrorsInARow) break;
                }
            }
            s.EndTick(now, silent);
        }

        public void Close() => Session.Close();

        public void Dispose() => socket.Dispose();
    }
}

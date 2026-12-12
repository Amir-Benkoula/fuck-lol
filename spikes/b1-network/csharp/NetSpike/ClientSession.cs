// The client side of the transport, with no socket: tests feed it bytes and a time.
// Rules: TRANSPORT.md ("Checks on receive", client lines). Same behaviour as rust/src/client.rs.
// Nothing here waits, batches or throttles: one datagram per tick with every unacked input in it,
// and the newest snapshot is applied at once. Stays within C# 9 and netstandard2.1 (Unity, IL2CPP).

using System;
using System.Collections.Generic;
using System.Security.Cryptography;
using Google.Protobuf;
using NetSpike.Proto;

namespace NetSpike
{
    public enum DisconnectReason { Timeout, InputWindowOverflow, ServerDisconnect, Closed }

    public enum ClientState { Connecting, Connected, Disconnected }

    /// <summary>Everything the client counts. Drops are counted per reason.</summary>
    public sealed class ClientReport
    {
        public ulong InputsSent;
        /// <summary>Snapshots in accepted datagrams after welcome: applied + stale.</summary>
        public ulong SnapshotsReceived;
        public ulong SnapshotsApplied;
        public ulong StaleDropped;
        public ulong SnapshotsBeforeWelcome;
        public ulong RttSamples;
        public ulong RttMsSum;
        public uint HighestInputAck;
        public ulong LastAppliedTick;
        public ulong DroppedSize;
        public ulong DroppedDecode;
        public ulong DroppedProtocolId;
        public ulong DroppedCookie;
        public ulong DroppedCaps;
        public ulong DatagramsRead;
        public ulong RecvErrors;
        public ulong DatagramsSent;
        public ulong DisconnectsSent;
        public ulong SendsRefusedSize;
        public ulong SendsDropped;
        /// <summary>UDP payload bytes.</summary>
        public ulong BytesSent;
        public ulong BytesReceived;
        /// <summary>From the first hello to the first applied snapshot.</summary>
        public TimeSpan? ConnectTime;
        public ulong Ticks;

        public ulong RttMsAvg => RttSamples == 0 ? 0 : (RttMsSum + RttSamples / 2) / RttSamples;
    }

    public sealed class ClientSession
    {
        public const uint ProtocolId = 0xC0FFEE01;
        public const uint ProtocolVersion = 1;
        public const int MaxDatagram = 1200;
        public const int MaxChampions = 10;
        public const int MaxInputsPerDatagram = 38;
        public static readonly TimeSpan Timeout = TimeSpan.FromSeconds(5);
        const int DisconnectCopies = 5;
        static readonly TimeSpan PingPeriod = TimeSpan.FromSeconds(1);

        readonly Func<byte[], bool> send;
        readonly uint wantedInputs;
        readonly string playerName;
        readonly ulong nonce;
        readonly List<Input> unacked = new List<Input>();
        ulong cookie;
        TimeSpan? started;
        TimeSpan nextPing;
        uint nextSeq = 1;

        public ClientReport Report { get; } = new ClientReport();
        public ClientState State { get; private set; } = ClientState.Connecting;
        public DisconnectReason? Reason { get; private set; }
        /// <summary>Time of the last accepted datagram (the start of the 5 s timer).</summary>
        public TimeSpan LastRx { get; private set; }
        public ulong Cookie => cookie;

        /// <param name="send">Sends one datagram; returns false if it could not leave.</param>
        public ClientSession(uint inputs, string playerName, Func<byte[], bool> send)
        {
            wantedInputs = inputs;
            this.playerName = playerName;
            this.send = send;
            var b = new byte[8];
            while (nonce == 0)
            {
                RandomNumberGenerator.Fill(b);
                nonce = BitConverter.ToUInt64(b, 0);
            }
        }

        public bool IsDisconnected => State == ClientState.Disconnected;

        /// <summary>First half of a tick: starts the clocks. The caller then feeds every waiting datagram to Receive.</summary>
        public void BeginTick(TimeSpan now)
        {
            if (IsDisconnected) return;
            Report.Ticks++;
            if (started == null)
            {
                started = now;
                LastRx = now;
            }
        }

        /// <summary>Second half: checks the timeout, creates this tick's input, sends one datagram.
        /// With silent set, it only checks the timeout (the --silent-after test mode).</summary>
        public void EndTick(TimeSpan now, bool silent = false)
        {
            if (IsDisconnected) return;
            if (now - LastRx >= Timeout)
            {
                End(DisconnectReason.Timeout);
                return;
            }
            if (silent) return;
            if (State == ClientState.Connected && nextSeq <= wantedInputs)
            {
                if (unacked.Count >= MaxInputsPerDatagram)
                {
                    Disconnect(DisconnectReason.InputWindowOverflow);
                    return;
                }
                unacked.Add(NewInput(nextSeq));
                nextSeq++;
                Report.InputsSent++;
            }
            SendTick(now);
        }

        /// <summary>Tells the server at once, then ends the session. Sends nothing before a cookie is adopted.</summary>
        public void Close()
        {
            if (!IsDisconnected) Disconnect(DisconnectReason.Closed);
        }

        void End(DisconnectReason reason)
        {
            State = ClientState.Disconnected;
            Reason = reason;
        }

        void Disconnect(DisconnectReason reason)
        {
            if (cookie != 0)
            {
                var dg = new ClientDatagram { ProtocolId = ProtocolId, Cookie = cookie, Disconnect = true };
                for (int i = 0; i < DisconnectCopies; i++)
                    if (Send(dg)) Report.DisconnectsSent++;
            }
            End(reason);
        }

        /// <summary>Receive checks, in the order of TRANSPORT.md. A failed check drops and counts; no reply; nothing throws.</summary>
        public void Receive(byte[] data, int length, TimeSpan now)
        {
            var r = Report;
            r.DatagramsRead++;
            r.BytesReceived += (ulong)length;
            if (IsDisconnected) return;
            if (length > MaxDatagram) { r.DroppedSize++; return; }
            ServerDatagram dg;
            try { dg = ServerDatagram.Parser.ParseFrom(data, 0, length); }
            catch (Exception) { r.DroppedDecode++; return; }
            if (dg.ProtocolId != ProtocolId) { r.DroppedProtocolId++; return; }
            if (cookie == 0)
            {
                // Only a challenge reply that echoes the current nonce is read.
                if (dg.ClientNonce != nonce || dg.Cookie == 0) { r.DroppedCookie++; return; }
                cookie = dg.Cookie;
                LastRx = now;
                return;
            }
            if (dg.Cookie != cookie) { r.DroppedCookie++; return; }
            // A welcome is padded to exactly 1,200 B (the Rust client lacks this check).
            if (dg.Welcome != null && length != MaxDatagram) { r.DroppedSize++; return; }
            if (!CapsOk(dg)) { r.DroppedCaps++; return; }
            if (dg.ClientNonce != 0) return; // a later challenge reply: ignored
            LastRx = now;
            if (dg.Disconnect) { End(DisconnectReason.ServerDisconnect); return; }
            if (State == ClientState.Connecting)
            {
                if (dg.Welcome != null) State = ClientState.Connected;
                else
                {
                    if (dg.Snapshot != null) r.SnapshotsBeforeWelcome++;
                    return;
                }
            }
            if (dg.InputAck > r.HighestInputAck)
            {
                r.HighestInputAck = dg.InputAck;
                int n = 0;
                while (n < unacked.Count && unacked[n].ClientSeq <= dg.InputAck) n++;
                unacked.RemoveRange(0, n);
            }
            if (dg.Snapshot != null)
            {
                r.SnapshotsReceived++;
                if (dg.Snapshot.Tick > r.LastAppliedTick)
                {
                    r.LastAppliedTick = dg.Snapshot.Tick;
                    r.SnapshotsApplied++;
                    if (r.ConnectTime == null) r.ConnectTime = now - (started ?? now);
                }
                else r.StaleDropped++;
            }
            if (dg.Pong != null)
            {
                r.RttSamples++;
                ulong nowMs = (ulong)now.TotalMilliseconds;
                r.RttMsSum += nowMs > dg.Pong.SentAt ? nowMs - dg.Pong.SentAt : 0;
            }
        }

        static bool CapsOk(ServerDatagram dg)
        {
            if (dg.Welcome != null && dg.Welcome.PlayerId > 255) return false;
            if (dg.Snapshot != null)
            {
                if (dg.Snapshot.Champions.Count > MaxChampions) return false;
                foreach (var c in dg.Snapshot.Champions)
                    if (c.Owner > 255) return false;
            }
            return true;
        }

        void SendTick(TimeSpan now)
        {
            var dg = new ClientDatagram { ProtocolId = ProtocolId, Cookie = cookie };
            if (State == ClientState.Connecting)
            {
                dg.ClientNonce = nonce;
                dg.Hello = new Hello { ProtocolVersion = ProtocolVersion, PlayerName = playerName };
                // A hello carries no inputs, so it is far below the limit before padding.
                dg.Padding = ByteString.CopyFrom(new byte[MaxDatagram - dg.CalculateSize() - 3]);
            }
            else
            {
                dg.Inputs.AddRange(unacked);
                dg.SnapshotAck = Report.LastAppliedTick;
                if (now >= nextPing)
                {
                    dg.Ping = new Ping { SentAt = (ulong)now.TotalMilliseconds };
                    nextPing = now + PingPeriod;
                }
            }
            Send(dg);
        }

        /// <summary>Encodes and sends one datagram. Returns whether it left.</summary>
        bool Send(ClientDatagram dg)
        {
            byte[] bytes = dg.ToByteArray();
            if (bytes.Length > MaxDatagram) { Report.SendsRefusedSize++; return false; }
            bool ok;
            try { ok = send(bytes); }
            catch (Exception) { ok = false; }
            if (!ok) { Report.SendsDropped++; return false; }
            Report.DatagramsSent++;
            Report.BytesSent += (ulong)bytes.Length;
            return true;
        }

        static Input NewInput(uint seq)
        {
            // Large raw values keep the encoded size at its worst case.
            long big = ((long)seq << 32) | 1;
            return new Input { ClientSeq = seq, Commands = { new Command { MoveTo = new MoveTo { XRaw = big, YRaw = big } } } };
        }
    }
}

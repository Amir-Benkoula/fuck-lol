// The client's receive checks, driven with bytes and a time, no network.
// Mirrors the client cases of rust/tests/transport.rs (oversized_fields_are_dropped, snapshot_not_newer_is_not_applied).

using System;
using System.Collections.Generic;
using Google.Protobuf;
using NetSpike.Proto;
using Xunit;

namespace NetSpike.Tests
{
    public class ClientTests
    {
        const uint ProtocolId = 0xC0FFEE01;
        const ulong Cookie = 0xFEDCBA9876543210;

        sealed class Harness
        {
            public readonly List<byte[]> Sent = new List<byte[]>();
            public readonly ClientSession Session;
            public TimeSpan Now = TimeSpan.Zero;

            public Harness(uint inputs = 300)
            {
                Session = new ClientSession(inputs, "player", b => { Sent.Add(b); return true; });
            }

            public ClientReport R => Session.Report;

            public void Tick()
            {
                Now += TimeSpan.FromMilliseconds(33);
                Session.BeginTick(Now);
                Session.EndTick(Now);
            }

            public void Feed(byte[] bytes) => Session.Receive(bytes, bytes.Length, Now);

            public void Feed(ServerDatagram dg) => Feed(dg.ToByteArray());

            // The client's nonce, read from its own hello as a server would.
            public ulong Nonce()
            {
                if (Sent.Count == 0) Tick();
                return ClientDatagram.Parser.ParseFrom(Sent[0]).ClientNonce;
            }

            public void AdoptCookie()
            {
                Feed(new ServerDatagram { ProtocolId = ProtocolId, Cookie = Cookie, ClientNonce = Nonce() });
                Assert.Equal(Cookie, Session.Cookie);
            }

            public void Handshake()
            {
                AdoptCookie();
                Tick();
                Feed(Welcome());
                Assert.Equal(ClientState.Connected, Session.State);
            }
        }

        static byte[] Welcome(ulong cookie = Cookie, uint playerId = 1)
        {
            var dg = new ServerDatagram { ProtocolId = ProtocolId, Cookie = cookie, Welcome = new Welcome { PlayerId = playerId, TickRate = 30 } };
            dg.Padding = ByteString.CopyFrom(new byte[ClientSession.MaxDatagram - dg.CalculateSize() - 3]);
            return dg.ToByteArray();
        }

        static ServerDatagram Snap(ulong tick, int champions = 1, uint owner = 1, ulong cookie = Cookie)
        {
            var s = new Snapshot { Tick = tick };
            for (uint i = 0; i < champions; i++)
                s.Champions.Add(new Champion { Id = i + 1, Owner = owner, XRaw = 1L << 32, YRaw = -(1L << 32) });
            return new ServerDatagram { ProtocolId = ProtocolId, Cookie = cookie, Snapshot = s };
        }

        static ulong Drops(ClientReport r)
            => r.DroppedSize + r.DroppedDecode + r.DroppedProtocolId + r.DroppedCookie + r.DroppedCaps;

        // Feeds one bad datagram: only `counter` goes up, by one; state, cookie and tick stay; nothing throws.
        static void ExpectDrop(Harness h, byte[] bad, Func<ClientReport, ulong> counter)
        {
            var state = h.Session.State;
            ulong cookie = h.Session.Cookie, tick = h.R.LastAppliedTick, applied = h.R.SnapshotsApplied;
            ulong c0 = counter(h.R), d0 = Drops(h.R);
            h.Feed(bad);
            Assert.Equal(c0 + 1, counter(h.R));
            Assert.Equal(d0 + 1, Drops(h.R));
            Assert.Equal(state, h.Session.State);
            Assert.Equal(cookie, h.Session.Cookie);
            Assert.Equal(tick, h.R.LastAppliedTick);
            Assert.Equal(applied, h.R.SnapshotsApplied);
        }

        static void ExpectNextSnapshotApplied(Harness h, ulong tick)
        {
            ulong applied = h.R.SnapshotsApplied;
            h.Feed(Snap(tick));
            Assert.Equal(applied + 1, h.R.SnapshotsApplied);
            Assert.Equal(tick, h.R.LastAppliedTick);
        }

        [Fact]
        public void WrongProtocolIdIsDropped()
        {
            var h = new Harness();
            h.Handshake();
            var bad = Snap(1);
            bad.ProtocolId = 0xDEADBEEF;
            ExpectDrop(h, bad.ToByteArray(), r => r.DroppedProtocolId);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void WrongCookieIsDropped()
        {
            var h = new Harness();
            h.Handshake();
            ExpectDrop(h, Snap(1, cookie: Cookie + 1).ToByteArray(), r => r.DroppedCookie);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void MoreThan1200BytesIsDropped()
        {
            var h = new Harness();
            h.Handshake();
            var big = Snap(1);
            big.Padding = ByteString.CopyFrom(new byte[1300]);
            ExpectDrop(h, big.ToByteArray(), r => r.DroppedSize);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void GarbageBytesAreDropped()
        {
            var h = new Harness();
            h.Handshake();
            var garbage = new byte[40];
            Array.Fill(garbage, (byte)0xFF);
            ExpectDrop(h, garbage, r => r.DroppedDecode);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void WelcomeShorterThan1200BytesIsDropped()
        {
            var h = new Harness();
            h.AdoptCookie();
            h.Tick();
            var shortWelcome = new ServerDatagram { ProtocolId = ProtocolId, Cookie = Cookie, Welcome = new Welcome { PlayerId = 1, TickRate = 30 } };
            ExpectDrop(h, shortWelcome.ToByteArray(), r => r.DroppedSize);
            Assert.Equal(ClientState.Connecting, h.Session.State);
            h.Feed(Welcome());
            Assert.Equal(ClientState.Connected, h.Session.State);
        }

        [Fact]
        public void ChallengeReplyWithAnotherNonceIsDropped()
        {
            var h = new Harness();
            ulong nonce = h.Nonce();
            ExpectDrop(h, new ServerDatagram { ProtocolId = ProtocolId, Cookie = Cookie, ClientNonce = nonce + 1 }.ToByteArray(), r => r.DroppedCookie);
            Assert.Equal(0UL, h.Session.Cookie);
            h.AdoptCookie();
        }

        [Fact]
        public void SnapshotNotNewerIsNotApplied()
        {
            var h = new Harness();
            h.Handshake();
            h.Feed(Snap(5));
            Assert.Equal((5UL, 1UL, 0UL), (h.R.LastAppliedTick, h.R.SnapshotsApplied, h.R.StaleDropped));
            h.Feed(Snap(3));
            Assert.Equal((5UL, 1UL, 1UL), (h.R.LastAppliedTick, h.R.SnapshotsApplied, h.R.StaleDropped));
            h.Feed(Snap(5));
            Assert.Equal((5UL, 1UL, 2UL), (h.R.LastAppliedTick, h.R.SnapshotsApplied, h.R.StaleDropped));
            h.Feed(Snap(6));
            Assert.Equal((6UL, 2UL, 2UL), (h.R.LastAppliedTick, h.R.SnapshotsApplied, h.R.StaleDropped));
            Assert.Equal(h.R.SnapshotsReceived, h.R.SnapshotsApplied + h.R.StaleDropped);
        }

        [Fact]
        public void SnapshotBeforeWelcomeIsIgnored()
        {
            var h = new Harness();
            h.AdoptCookie();
            h.Feed(Snap(5));
            Assert.Equal(1UL, h.R.SnapshotsBeforeWelcome);
            Assert.Equal((0UL, 0UL, 0UL), (h.R.SnapshotsReceived, h.R.SnapshotsApplied, h.R.LastAppliedTick));
            Assert.Equal(0UL, Drops(h.R));
            Assert.Equal(ClientState.Connecting, h.Session.State);
            h.Tick();
            h.Feed(Welcome());
            ExpectNextSnapshotApplied(h, 5);
        }

        [Fact]
        public void ChampionOwnerAbove255IsDropped()
        {
            var h = new Harness();
            h.Handshake();
            ExpectDrop(h, Snap(1, owner: 256).ToByteArray(), r => r.DroppedCaps);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void MoreThanTenChampionsAreDropped()
        {
            var h = new Harness();
            h.Handshake();
            ExpectDrop(h, Snap(1, champions: 11).ToByteArray(), r => r.DroppedCaps);
            ExpectNextSnapshotApplied(h, 1);
        }

        [Fact]
        public void InputWindowOverflowDisconnects()
        {
            var h = new Harness();
            h.Handshake();
            for (int i = 0; i < 38; i++) h.Tick();
            Assert.Equal(ClientState.Connected, h.Session.State);
            h.Tick(); // the 39th tick without an ack: 38 inputs are unacked
            Assert.Equal(ClientState.Disconnected, h.Session.State);
            Assert.Equal(DisconnectReason.InputWindowOverflow, h.Session.Reason);
            var datagrams = h.Sent.ConvertAll(b => ClientDatagram.Parser.ParseFrom(b));
            var withInputs = datagrams.FindAll(d => d.Inputs.Count > 0);
            Assert.Equal(38, withInputs[withInputs.Count - 1].Inputs.Count);
            Assert.All(h.Sent, b => Assert.True(b.Length <= ClientSession.MaxDatagram));
            Assert.Equal(5, datagrams.FindAll(d => d.Disconnect).Count);
            Assert.Equal(5UL, h.R.DisconnectsSent);
        }

        [Fact]
        public void WelcomeWithPlayerIdAbove255IsDropped()
        {
            var h = new Harness();
            h.AdoptCookie();
            h.Tick();
            ExpectDrop(h, Welcome(playerId: 256), r => r.DroppedCaps);
            Assert.Equal(ClientState.Connecting, h.Session.State);
            h.Feed(Welcome());
            Assert.Equal(ClientState.Connected, h.Session.State);
        }
    }
}

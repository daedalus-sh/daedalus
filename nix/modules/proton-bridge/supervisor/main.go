// bridge-supervisor runs Proton Mail Bridge in its gRPC mode, as its child,
// and is the one client of that interface. It is compiled inside Bridge's own
// source tree (stacks/proton-bridge/proton-bridge.nix), so it speaks exactly
// the generated client of the release it supervises, from the same pinned
// modules.
//
// The gRPC mode is the only one in which Bridge reports anything (its users,
// sync progress, its settings), and Bridge quits the moment the client of its
// event stream goes away — so the two live and die together, on purpose. In
// order:
//   - start Bridge with --parent-pid set to this process, wait for the
//     connection file it writes, dial its unix socket with the certificate
//     and token from that file;
//   - hold the event stream;
//   - converge the settings this box wants, at every start;
//   - read each account's mailbox through Bridge's own IMAP listener, read
//     only (mailbox.go), every few minutes and after a sync;
//   - write status.json for the control plane (status.go): a file on a
//     read-only mount, so nothing outside this container can ask Bridge
//     anything;
//   - serve the Proton Mail MCP server, which shares this network
//     namespace, its login and Bridge's certificate on loopback (creds.go);
//   - on SIGTERM ask Bridge to quit cleanly, which Bridge, having no signal
//     handling of its own, never does by itself.
//
// The Bridge password, which GetUserList returns, is used for that IMAP login
// and handed to the MCP server over loopback; it is never written anywhere.
// The gRPC token never leaves this process.
package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"errors"
	"log"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strconv"
	"syscall"
	"time"

	// The box's TZ names the zone the mailbox's days are counted in; the
	// image carries no zoneinfo of its own.
	_ "time/tzdata"

	pb "github.com/ProtonMail/proton-bridge/v3/internal/frontend/grpc"
	"github.com/ProtonMail/proton-bridge/v3/internal/service"
	"google.golang.org/grpc"
	"google.golang.org/grpc/credentials"
	"google.golang.org/grpc/metadata"
	"google.golang.org/protobuf/types/known/emptypb"
	"google.golang.org/protobuf/types/known/wrapperspb"
)

const readEvery = 5 * time.Minute

// converge applies what this box wants, every start: nothing here runs a
// downloaded update (no launcher), Bridge's heartbeat stays home, no desktop
// autostart file, and both listeners speak TLS from the first byte (the
// STARTTLS ones accept a plaintext login).
func converge(ctx context.Context, c pb.BridgeClient) {
	logErr := func(what string, err error) {
		if err != nil {
			log.Printf("setting %s: %v", what, err)
		}
	}
	_, err := c.SetIsAutomaticUpdateOn(ctx, wrapperspb.Bool(false))
	logErr("automatic updates off", err)
	_, err = c.SetIsTelemetryDisabled(ctx, wrapperspb.Bool(true))
	logErr("telemetry off", err)
	_, err = c.SetIsAutostartOn(ctx, wrapperspb.Bool(false))
	logErr("autostart off", err)
	ms, err := c.MailServerSettings(ctx, &emptypb.Empty{})
	if err != nil {
		logErr("read mail server settings", err)
		return
	}
	if !ms.GetUseSSLForImap() || !ms.GetUseSSLForSmtp() {
		ms.UseSSLForImap, ms.UseSSLForSmtp = true, true
		_, err = c.SetMailServerSettings(ctx, ms)
		logErr("SSL for IMAP and SMTP", err)
	}
}

// readAll reads every connected account's mailbox and measures the cache. It
// runs off the main loop, which owns the state; the passwords it fetches stay
// in this function.
func readAll(ctx context.Context, c pb.BridgeClient, imap endpoint, dataDir string) readResult {
	r := readResult{mailboxes: map[string]*mailbox{}, failures: map[string]string{}, disk: measureDisk(dataDir)}
	ul, err := c.GetUserList(ctx, &emptypb.Empty{})
	if err != nil {
		log.Printf("mailbox: user list: %v", err)
		return r
	}
	for _, u := range ul.GetUsers() {
		if u.GetState() != pb.UserState_CONNECTED || len(u.GetAddresses()) == 0 {
			continue
		}
		mb, err := readMailbox(imap.Port, imap.SSL, u.GetAddresses()[0], string(u.GetPassword()), u.GetAddresses())
		if err != nil {
			log.Printf("mailbox: %v", err)
			r.failures[u.GetId()] = err.Error()
			continue
		}
		r.mailboxes[u.GetId()] = mb
	}
	return r
}

func waitConfig(path string, exited <-chan error, limit time.Duration) (*service.Config, error) {
	deadline := time.After(limit)
	for {
		var cfg service.Config
		if err := cfg.Load(path); err == nil && cfg.FileSocketPath != "" && cfg.Token != "" {
			return &cfg, nil
		}
		select {
		case err := <-exited:
			return nil, errors.Join(errors.New("bridge exited before serving"), err)
		case <-deadline:
			return nil, errors.New("bridge wrote no gRPC config in time")
		case <-time.After(200 * time.Millisecond):
		}
	}
}

func main() {
	log.SetFlags(0)
	log.SetPrefix("bridge-supervisor: ")

	bin, statusFile := os.Getenv("BRIDGE_BIN"), os.Getenv("STATUS_FILE")
	if bin == "" || statusFile == "" {
		log.Fatal("BRIDGE_BIN and STATUS_FILE must be set")
	}
	configDir, err := os.UserConfigDir()
	if err != nil {
		log.Fatal(err)
	}
	dataDir := os.Getenv("XDG_DATA_HOME")
	configPath := filepath.Join(configDir, "protonmail", "bridge-v3", "grpcServerConfig.json")

	s := &state{path: statusFile, sync: map[string]syncStatus{}, mailboxes: map[string]*mailbox{}}
	s.st = status{SchemaVersion: schemaVersion, Phase: "starting", StartedAt: time.Now().UTC(), Users: []user{}, Events: []event{}}
	s.write()

	// A file left by the previous run names a dead socket and token.
	_ = os.Remove(configPath)
	cmd := exec.Command(bin, "--grpc", "--no-window", "--log-level", "warn", "--parent-pid", strconv.Itoa(os.Getpid()))
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err := cmd.Start(); err != nil {
		log.Fatalf("start bridge: %v", err)
	}
	exited := make(chan error, 1)
	go func() { exited <- cmd.Wait() }()
	fail := func(format string, args ...any) {
		log.Printf(format, args...)
		_ = cmd.Process.Kill()
		os.Exit(1)
	}

	cfg, err := waitConfig(configPath, exited, 90*time.Second)
	if err != nil {
		fail("%v", err)
	}
	pool := x509.NewCertPool()
	if !pool.AppendCertsFromPEM([]byte(cfg.Cert)) {
		fail("the gRPC config carries no usable certificate")
	}
	// Bridge's per-start certificate names 127.0.0.1 only; it is the root of
	// trust here, so the name it carries is the name to verify.
	creds := credentials.NewTLS(&tls.Config{RootCAs: pool, ServerName: "127.0.0.1", MinVersion: tls.VersionTLS12})
	conn, err := grpc.NewClient("unix://"+cfg.FileSocketPath, grpc.WithTransportCredentials(creds))
	if err != nil {
		fail("dial: %v", err)
	}
	client := pb.NewBridgeClient(conn)
	ctx := metadata.AppendToOutgoingContext(context.Background(), "server-token", cfg.Token)

	stream, err := client.RunEventStream(ctx, &pb.EventStreamRequest{ClientPlatform: os.Getenv("BRIDGE_PLATFORM")})
	if err != nil {
		fail("event stream: %v", err)
	}
	events, streamErr := make(chan *pb.StreamEvent, 64), make(chan error, 1)
	go func() {
		for {
			ev, err := stream.Recv()
			if err != nil {
				streamErr <- err
				return
			}
			events <- ev
		}
	}()

	converge(ctx, client)
	s.st.Phase = "running"
	s.refresh(ctx, client)
	s.write()

	if certPem, err := exportCertificate(ctx, client); err != nil {
		log.Printf("credentials endpoint not started: certificate export: %v", err)
	} else {
		go serveCredentials(ctx, client, certPem)
	}

	reads, reading := make(chan readResult, 1), false
	startRead := func() {
		if reading || s.st.IMAP.Port == 0 {
			return
		}
		reading = true
		imap := s.st.IMAP
		go func() { reads <- readAll(ctx, client, imap, dataDir) }()
	}
	startRead()

	sigs := make(chan os.Signal, 1)
	signal.Notify(sigs, syscall.SIGTERM, syscall.SIGINT)
	flush, heartbeat, reread := time.NewTicker(time.Second), time.NewTicker(30*time.Second), time.NewTicker(readEvery)
	for {
		select {
		case ev := <-events:
			s.handle(ctx, client, ev)
			if s.wantRead {
				s.wantRead = false
				startRead()
			}
		case r := <-reads:
			reading = false
			s.apply(r)
		case <-flush.C:
			if s.dirty {
				s.write()
			}
		case <-heartbeat.C:
			s.refresh(ctx, client)
			s.write()
		case <-reread.C:
			startRead()
		case err := <-streamErr:
			fail("event stream ended: %v", err)
		case err := <-exited:
			log.Printf("bridge exited: %v", err)
			os.Exit(1)
		case <-sigs:
			qctx, cancel := context.WithTimeout(ctx, 5*time.Second)
			_, _ = client.Quit(qctx, &emptypb.Empty{})
			cancel()
			select {
			case <-exited:
			case <-time.After(15 * time.Second):
				_ = cmd.Process.Kill()
			}
			os.Exit(0)
		}
	}
}

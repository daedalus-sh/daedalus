package main

import (
	"context"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"time"

	pb "github.com/ProtonMail/proton-bridge/v3/internal/frontend/grpc"
	"google.golang.org/protobuf/types/known/emptypb"
	"google.golang.org/protobuf/types/known/wrapperspb"
)

// credsListen is loopback inside this container's network namespace, which
// the Proton Mail MCP server shares: the two programs in the namespace are
// Bridge and that server, and the fence admits nothing from outside to this
// port. It hands the server what it needs to log in to Bridge and nothing
// else; the password is read from Bridge on every request and never kept.
const credsListen = "127.0.0.1:1189"

type credsEndpoint struct {
	Host string `json:"host"`
	Port int32  `json:"port"`
	SSL  bool   `json:"ssl"`
}

type credsAccount struct {
	ID        string   `json:"id"`
	Username  string   `json:"username"`
	State     string   `json:"state"`
	Addresses []string `json:"addresses"`
	Password  string   `json:"password"`
}

type credsResponse struct {
	SchemaVersion  int            `json:"schemaVersion"`
	IMAP           credsEndpoint  `json:"imap"`
	SMTP           credsEndpoint  `json:"smtp"`
	CertificatePem string         `json:"certificatePem"`
	Accounts       []credsAccount `json:"accounts"`
}

// exportCertificate asks Bridge for the certificate its IMAP and SMTP
// listeners present, so the MCP server can pin it. The RPC returns at once
// and Bridge writes cert.pem, then key.pem, from a goroutine
// (grpc/service_cert.go), so wait for the key: once it exists the
// certificate is whole. The key is removed at once.
func exportCertificate(ctx context.Context, c pb.BridgeClient) (string, error) {
	dir, err := os.MkdirTemp("", "bridge-cert")
	if err != nil {
		return "", err
	}
	defer func() { _ = os.RemoveAll(dir) }()
	if _, err := c.ExportTLSCertificates(ctx, wrapperspb.String(dir)); err != nil {
		return "", err
	}
	key := filepath.Join(dir, "key.pem")
	for deadline := time.Now().Add(10 * time.Second); ; {
		if _, err := os.Stat(key); err == nil {
			break
		}
		if time.Now().After(deadline) {
			return "", errors.New("bridge wrote no certificate in time")
		}
		time.Sleep(100 * time.Millisecond)
	}
	_ = os.Remove(key)
	b, err := os.ReadFile(filepath.Join(dir, "cert.pem"))
	if err != nil {
		return "", err
	}
	return string(b), nil
}

func serveCredentials(ctx context.Context, c pb.BridgeClient, certPem string) {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /v1/account", func(w http.ResponseWriter, r *http.Request) {
		rctx, cancel := context.WithTimeout(ctx, 10*time.Second)
		defer cancel()
		ms, err := c.MailServerSettings(rctx, &emptypb.Empty{})
		if err != nil {
			http.Error(w, "bridge did not answer", http.StatusServiceUnavailable)
			return
		}
		ul, err := c.GetUserList(rctx, &emptypb.Empty{})
		if err != nil {
			http.Error(w, "bridge did not answer", http.StatusServiceUnavailable)
			return
		}
		res := credsResponse{
			SchemaVersion:  1,
			IMAP:           credsEndpoint{Host: "127.0.0.1", Port: ms.GetImapPort(), SSL: ms.GetUseSSLForImap()},
			SMTP:           credsEndpoint{Host: "127.0.0.1", Port: ms.GetSmtpPort(), SSL: ms.GetUseSSLForSmtp()},
			CertificatePem: certPem,
			Accounts:       []credsAccount{},
		}
		for _, u := range ul.GetUsers() {
			res.Accounts = append(res.Accounts, credsAccount{
				ID:        u.GetId(),
				Username:  u.GetUsername(),
				State:     userState(u.GetState()),
				Addresses: u.GetAddresses(),
				Password:  string(u.GetPassword()),
			})
		}
		w.Header().Set("Content-Type", "application/json")
		w.Header().Set("Cache-Control", "no-store")
		_ = json.NewEncoder(w).Encode(res)
	})
	srv := &http.Server{Addr: credsListen, Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	if err := srv.ListenAndServe(); err != nil {
		log.Printf("credentials endpoint: %v", err)
	}
}

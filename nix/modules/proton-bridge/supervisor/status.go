package main

import (
	"context"
	"encoding/json"
	"fmt"
	"log"
	"os"
	"strings"
	"time"

	pb "github.com/ProtonMail/proton-bridge/v3/internal/frontend/grpc"
	"google.golang.org/protobuf/types/known/emptypb"
)

const (
	schemaVersion = 2
	keepEvents    = 30
)

type endpoint struct {
	Port int32 `json:"port"`
	SSL  bool  `json:"ssl"`
}

type syncStatus struct {
	State          string     `json:"state"` // "syncing" | "idle"
	Progress       float64    `json:"progress"`
	ElapsedMs      int64      `json:"elapsedMs"`
	RemainingMs    int64      `json:"remainingMs"`
	StartedAt      *time.Time `json:"startedAt"`
	FinishedAt     *time.Time `json:"finishedAt"`
	LastDurationMs *int64     `json:"lastDurationMs"`
}

type user struct {
	ID         string     `json:"id"`
	Username   string     `json:"username"`
	State      string     `json:"state"` // "connected" | "locked" | "signed-out"
	SplitMode  bool       `json:"splitMode"`
	Addresses  []string   `json:"addresses"`
	UsedBytes  int64      `json:"usedBytes"`
	TotalBytes int64      `json:"totalBytes"`
	Sync       syncStatus `json:"sync"`
	Mailbox    *mailbox   `json:"mailbox"`
}

type event struct {
	At     time.Time `json:"at"`
	Kind   string    `json:"kind"`
	Detail string    `json:"detail,omitempty"`
}

// Each one absent when Bridge did not answer for it.
type settings struct {
	Keychain           *string `json:"keychain,omitempty"`
	AllMailVisible     *bool   `json:"allMailVisible,omitempty"`
	AlternativeRouting *bool   `json:"alternativeRouting,omitempty"`
	TelemetryDisabled  *bool   `json:"telemetryDisabled,omitempty"`
	AutomaticUpdates   *bool   `json:"automaticUpdates,omitempty"`
	EarlyAccess        *bool   `json:"earlyAccess,omitempty"`
}

type status struct {
	SchemaVersion int       `json:"schemaVersion"`
	Phase         string    `json:"phase"` // "starting" | "running"
	StartedAt     time.Time `json:"startedAt"`
	UpdatedAt     time.Time `json:"updatedAt"`
	Version       string    `json:"version"`
	Online        *bool     `json:"online"`
	IMAP          endpoint  `json:"imap"`
	SMTP          endpoint  `json:"smtp"`
	Settings      settings  `json:"settings"`
	Disk          *disk     `json:"disk"`
	Users         []user    `json:"users"`
	Events        []event   `json:"events"`
}

type state struct {
	path      string
	st        status
	sync      map[string]syncStatus
	mailboxes map[string]*mailbox
	dirty     bool
	wantRead  bool
}

func (s *state) note(kind, detail string) {
	s.st.Events = append([]event{{At: time.Now().UTC(), Kind: kind, Detail: detail}}, s.st.Events...)
	if len(s.st.Events) > keepEvents {
		s.st.Events = s.st.Events[:keepEvents]
	}
	s.dirty = true
}

// write replaces the file by rename: the control plane mounts the directory,
// and a reader never sees half a document. 0640 in a setgid directory owned
// by the operator's group: subjects and senders are in it, so the operator
// (the control plane's container) reads it and nobody else on the host does.
func (s *state) write() {
	s.st.UpdatedAt = time.Now().UTC()
	for i := range s.st.Users {
		id := s.st.Users[i].ID
		if sy, ok := s.sync[id]; ok {
			s.st.Users[i].Sync = sy
		}
		s.st.Users[i].Mailbox = s.mailboxes[id]
	}
	b, err := json.MarshalIndent(s.st, "", "  ")
	if err != nil {
		log.Printf("status: %v", err)
		return
	}
	tmp := s.path + ".tmp"
	if err := os.WriteFile(tmp, append(b, '\n'), 0o640); err != nil {
		log.Printf("status: %v", err)
		return
	}
	// The umask is the entrypoint's 077; the group bit is the point.
	if err := os.Chmod(tmp, 0o640); err != nil {
		log.Printf("status: %v", err)
		return
	}
	if err := os.Rename(tmp, s.path); err != nil {
		log.Printf("status: %v", err)
		return
	}
	s.dirty = false
}

func userState(st pb.UserState) string {
	switch st {
	case pb.UserState_CONNECTED:
		return "connected"
	case pb.UserState_LOCKED:
		return "locked"
	default:
		return "signed-out"
	}
}

// listening reports whether anything in this network namespace listens on TCP
// port p. Bridge closes its IMAP listener whenever Proton's API is unreachable
// and reopens it on reconnect, so this is Bridge's own verdict on
// connectivity, read without opening a connection it would log. Its
// InternetStatus event only fires on a change, so on its own a steady
// connection would never be reported at all.
func listening(p int32) (bool, error) {
	b, err := os.ReadFile("/proc/net/tcp")
	if err != nil {
		return false, err
	}
	port := fmt.Sprintf(":%04X", p)
	for _, line := range strings.Split(string(b), "\n")[1:] {
		f := strings.Fields(line)
		if len(f) > 3 && strings.HasSuffix(f[1], port) && f[3] == "0A" { // 0A: LISTEN
			return true, nil
		}
	}
	return false, nil
}

func boolOf(v interface{ GetValue() bool }, err error) *bool {
	if err != nil {
		return nil
	}
	b := v.GetValue()
	return &b
}

// refresh re-reads what Bridge reports on request rather than by event.
func (s *state) refresh(ctx context.Context, c pb.BridgeClient) {
	e := &emptypb.Empty{}
	if v, err := c.Version(ctx, e); err == nil {
		s.st.Version = v.GetValue()
	}
	if ms, err := c.MailServerSettings(ctx, e); err == nil {
		s.st.IMAP = endpoint{Port: ms.GetImapPort(), SSL: ms.GetUseSSLForImap()}
		s.st.SMTP = endpoint{Port: ms.GetSmtpPort(), SSL: ms.GetUseSSLForSmtp()}
	}
	if s.st.IMAP.Port != 0 {
		if on, err := listening(s.st.IMAP.Port); err == nil {
			s.st.Online = &on
		}
	}
	var set settings
	if v, err := c.CurrentKeychain(ctx, e); err == nil {
		k := v.GetValue()
		set.Keychain = &k
	}
	set.AllMailVisible = boolOf(c.IsAllMailVisible(ctx, e))
	set.AlternativeRouting = boolOf(c.IsDoHEnabled(ctx, e))
	set.TelemetryDisabled = boolOf(c.IsTelemetryDisabled(ctx, e))
	set.AutomaticUpdates = boolOf(c.IsAutomaticUpdateOn(ctx, e))
	set.EarlyAccess = boolOf(c.IsBetaEnabled(ctx, e))
	s.st.Settings = set

	ul, err := c.GetUserList(ctx, e)
	if err != nil {
		log.Printf("user list: %v", err)
		return
	}
	users := make([]user, 0, len(ul.GetUsers()))
	for _, u := range ul.GetUsers() {
		// Not u.Password: the Bridge password is never copied out.
		users = append(users, user{
			ID:         u.GetId(),
			Username:   u.GetUsername(),
			State:      userState(u.GetState()),
			SplitMode:  u.GetSplitMode(),
			Addresses:  u.GetAddresses(),
			UsedBytes:  u.GetUsedBytes(),
			TotalBytes: u.GetTotalBytes(),
			Sync:       syncStatus{State: "idle"},
		})
	}
	s.st.Users = users
	s.dirty = true
}

func (s *state) handle(ctx context.Context, c pb.BridgeClient, ev *pb.StreamEvent) {
	now := time.Now().UTC()
	switch e := ev.GetEvent().(type) {
	case *pb.StreamEvent_App:
		switch {
		case e.App.GetInternetStatus() != nil:
			on := e.App.GetInternetStatus().GetConnected()
			s.st.Online = &on
			if on {
				s.note("online", "")
			} else {
				s.note("offline", "Proton's API is unreachable; IMAP and SMTP are closed until it is back")
			}
		case e.App.GetAllUsersLoaded() != nil:
			s.refresh(ctx, c)
		case e.App.GetUserNotification() != nil:
			n := e.App.GetUserNotification()
			s.note("notification", n.GetTitle()+": "+n.GetSubtitle())
		}
	case *pb.StreamEvent_User:
		u := e.User
		switch {
		case u.GetSyncStartedEvent() != nil:
			id := u.GetSyncStartedEvent().GetUserID()
			sy := s.sync[id]
			sy.State, sy.Progress, sy.ElapsedMs, sy.RemainingMs, sy.StartedAt = "syncing", 0, 0, 0, &now
			s.sync[id] = sy
			s.note("sync-started", "")
		case u.GetSyncProgressEvent() != nil:
			p := u.GetSyncProgressEvent()
			sy := s.sync[p.GetUserID()]
			if sy.StartedAt == nil {
				sy.StartedAt = &now
			}
			sy.State, sy.Progress, sy.ElapsedMs, sy.RemainingMs = "syncing", p.GetProgress(), p.GetElapsedMs(), p.GetRemainingMs()
			s.sync[p.GetUserID()] = sy
			s.dirty = true
		case u.GetSyncFinishedEvent() != nil:
			id := u.GetSyncFinishedEvent().GetUserID()
			sy := s.sync[id]
			took := sy.ElapsedMs
			if sy.StartedAt != nil {
				took = max(took, now.Sub(*sy.StartedAt).Milliseconds())
			}
			sy.State, sy.Progress, sy.RemainingMs, sy.FinishedAt, sy.LastDurationMs = "idle", 1, 0, &now, &took
			s.sync[id] = sy
			s.note("sync-finished", "")
			s.wantRead = true
		case u.GetUserDisconnected() != nil:
			s.note("disconnected", u.GetUserDisconnected().GetUsername())
			s.refresh(ctx, c)
		case u.GetUserChanged() != nil:
			s.refresh(ctx, c)
			s.wantRead = true
		case u.GetUsedBytesChangedEvent() != nil:
			ub := u.GetUsedBytesChangedEvent()
			for i := range s.st.Users {
				if s.st.Users[i].ID == ub.GetUserID() {
					s.st.Users[i].UsedBytes = ub.GetUsedBytes()
				}
			}
			s.dirty = true
		case u.GetImapLoginFailedEvent() != nil:
			s.note("imap-login-failed", u.GetImapLoginFailedEvent().GetUsername())
		case u.GetUserBadEvent() != nil:
			s.note("bad-event", u.GetUserBadEvent().GetErrorMessage())
		}
	case *pb.StreamEvent_Update:
		switch {
		case e.Update.GetForce() != nil:
			s.note("update-required", e.Update.GetForce().GetVersion())
		case e.Update.GetError() != nil:
			s.note("update-error", e.Update.GetError().GetType().String())
		}
	case *pb.StreamEvent_MailServerSettings:
		if e.MailServerSettings.GetError() != nil {
			s.note("mail-server-error", e.MailServerSettings.GetError().GetType().String())
		}
		s.refresh(ctx, c)
	case *pb.StreamEvent_Login:
		s.refresh(ctx, c)
		s.wantRead = true
	case *pb.StreamEvent_Keychain:
		if e.Keychain.GetHasNoKeychain() != nil {
			s.note("no-keychain", "")
		}
	case *pb.StreamEvent_GenericError:
		s.note("error", e.GenericError.GetCode().String())
	}
}

// readResult is one pass of the mailbox reader: per account, either a fresh
// read or the reason it failed.
type readResult struct {
	mailboxes map[string]*mailbox
	failures  map[string]string
	disk      *disk
}

// apply keeps an account's last good read when a new one fails, marked with
// the error, and notes the failure once rather than every pass.
func (s *state) apply(r readResult) {
	if r.disk != nil {
		s.st.Disk = r.disk
	}
	for id, mb := range r.mailboxes {
		s.mailboxes[id] = mb
	}
	for id, msg := range r.failures {
		prev := s.mailboxes[id]
		if prev == nil {
			prev = &mailbox{ReadAt: time.Now().UTC(), Folders: []folder{}, Days: []day{}, TopSenders: []sender{}, Recent: []recentMessage{}}
		} else {
			cp := *prev
			prev = &cp
		}
		if prev.Error == nil {
			s.note("mailbox-read-failed", msg)
		}
		m := msg
		prev.Error = &m
		s.mailboxes[id] = prev
	}
	s.dirty = true
}

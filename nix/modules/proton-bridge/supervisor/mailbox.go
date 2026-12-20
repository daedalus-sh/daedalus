package main

import (
	"crypto/tls"
	"fmt"
	"io/fs"
	"path/filepath"
	"sort"
	"strings"
	"time"

	goimap "github.com/emersion/go-imap"
	goimapclient "github.com/emersion/go-imap/client"
)

const (
	windowDays  = 30
	windowCap   = 5000
	recentCount = 15
	topCount    = 10
)

type folder struct {
	Name     string `json:"name"`
	Kind     string `json:"kind"` // "system" | "folder" | "label"
	Messages uint32 `json:"messages"`
	Unseen   uint32 `json:"unseen"`
}

type day struct {
	Day      string `json:"day"`
	Received int    `json:"received"`
	Sent     int    `json:"sent"`
}

type sender struct {
	Address string `json:"address"`
	Name    string `json:"name"`
	Count   int    `json:"count"`
}

type recentMessage struct {
	Date        time.Time `json:"date"`
	FromName    string    `json:"fromName"`
	FromAddress string    `json:"fromAddress"`
	Subject     string    `json:"subject"`
	Unread      bool      `json:"unread"`
	Flagged     bool      `json:"flagged"`
	Attachments bool      `json:"attachments"`
}

type mailbox struct {
	ReadAt       time.Time       `json:"readAt"`
	Error        *string         `json:"error"`
	Folders      []folder        `json:"folders"`
	Days         []day           `json:"days"`
	WindowCapped bool            `json:"windowCapped"`
	TopSenders   []sender        `json:"topSenders"`
	Recent       []recentMessage `json:"recent"`
}

type disk struct {
	MessageStoreBytes int64     `json:"messageStoreBytes"`
	IndexBytes        int64     `json:"indexBytes"`
	MeasuredAt        time.Time `json:"measuredAt"`
}

// readMailbox reads one account through Bridge's own IMAP listener, as any
// mail client would, and only ever after EXAMINE: nothing here marks, moves or
// changes a message. The listener is this container's loopback and its
// certificate Bridge's self-signed one, with no third party between the two
// processes to verify against — hence InsecureSkipVerify.
func readMailbox(port int32, ssl bool, login, password string, own []string) (*mailbox, error) {
	addr := fmt.Sprintf("127.0.0.1:%d", port)
	cfg := &tls.Config{InsecureSkipVerify: true} //nolint:gosec // same container, see above
	var (
		c   *goimapclient.Client
		err error
	)
	if ssl {
		c, err = goimapclient.DialTLS(addr, cfg)
	} else if c, err = goimapclient.Dial(addr); err == nil {
		err = c.StartTLS(cfg)
	}
	if err != nil {
		return nil, fmt.Errorf("connect: %w", err)
	}
	defer func() { _ = c.Logout() }()
	c.Timeout = time.Minute
	if err := c.Login(login, password); err != nil {
		return nil, fmt.Errorf("login: %w", err)
	}

	mb := &mailbox{ReadAt: time.Now().UTC(), Folders: []folder{}, Days: []day{}, TopSenders: []sender{}, Recent: []recentMessage{}}
	infos, done := make(chan *goimap.MailboxInfo, 64), make(chan error, 1)
	go func() { done <- c.List("", "*", infos) }()
	var listed []*goimap.MailboxInfo
	for mi := range infos {
		listed = append(listed, mi)
	}
	if err := <-done; err != nil {
		return nil, fmt.Errorf("list: %w", err)
	}
	all := ""
	for _, mi := range listed {
		if hasAttr(mi, goimap.NoSelectAttr) {
			continue
		}
		if hasAttr(mi, goimap.AllAttr) {
			all = mi.Name
		}
		st, err := c.Status(mi.Name, []goimap.StatusItem{goimap.StatusMessages, goimap.StatusUnseen})
		if err != nil {
			return nil, fmt.Errorf("status %s: %w", mi.Name, err)
		}
		mb.Folders = append(mb.Folders, folder{Name: mi.Name, Kind: kindOf(mi.Name), Messages: st.Messages, Unseen: st.Unseen})
	}
	if all != "" {
		if err := readWindow(c, all, own, mb); err != nil {
			return nil, err
		}
	}
	if err := readRecent(c, mb); err != nil {
		return nil, err
	}
	return mb, nil
}

func hasAttr(mi *goimap.MailboxInfo, attr string) bool {
	for _, a := range mi.Attributes {
		if strings.EqualFold(a, attr) {
			return true
		}
	}
	return false
}

// Bridge's layout: the system mailboxes at the top level, the account's
// folders under Folders/, its labels under Labels/.
func kindOf(name string) string {
	switch {
	case strings.HasPrefix(name, "Folders/"):
		return "folder"
	case strings.HasPrefix(name, "Labels/"):
		return "label"
	default:
		return "system"
	}
}

// readWindow counts the last windowDays of All Mail by arrival day, split by
// whether the sender is one of the account's own addresses, and ranks who
// the rest came from.
func readWindow(c *goimapclient.Client, name string, own []string, mb *mailbox) error {
	if _, err := c.Select(name, true); err != nil {
		return fmt.Errorf("examine %s: %w", name, err)
	}
	now := time.Now()
	start := time.Date(now.Year(), now.Month(), now.Day(), 0, 0, 0, 0, time.Local).AddDate(0, 0, -(windowDays - 1))
	byDay := make(map[string]int, windowDays)
	for i := 0; i < windowDays; i++ {
		key := start.AddDate(0, 0, i).Format(time.DateOnly)
		byDay[key] = i
		mb.Days = append(mb.Days, day{Day: key})
	}

	crit := goimap.NewSearchCriteria()
	crit.Since = start
	uids, err := c.UidSearch(crit)
	if err != nil {
		return fmt.Errorf("search: %w", err)
	}
	if len(uids) == 0 {
		return nil
	}
	sort.Slice(uids, func(i, j int) bool { return uids[i] < uids[j] })
	if len(uids) > windowCap {
		uids, mb.WindowCapped = uids[len(uids)-windowCap:], true
	}
	mine := make(map[string]bool, len(own))
	for _, a := range own {
		mine[strings.ToLower(a)] = true
	}

	set := new(goimap.SeqSet)
	set.AddNum(uids...)
	msgs, done := make(chan *goimap.Message, 256), make(chan error, 1)
	go func() {
		done <- c.UidFetch(set, []goimap.FetchItem{goimap.FetchEnvelope, goimap.FetchInternalDate}, msgs)
	}()
	senders := map[string]*sender{}
	for m := range msgs {
		i, ok := byDay[m.InternalDate.In(time.Local).Format(time.DateOnly)]
		if !ok {
			continue
		}
		from := firstFrom(m.Envelope)
		if from != nil && mine[strings.ToLower(from.Address())] {
			mb.Days[i].Sent++
			continue
		}
		mb.Days[i].Received++
		if from == nil {
			continue
		}
		key := strings.ToLower(from.Address())
		s := senders[key]
		if s == nil {
			s = &sender{Address: key}
			senders[key] = s
		}
		s.Count++
		if s.Name == "" {
			s.Name = from.PersonalName
		}
	}
	if err := <-done; err != nil {
		return fmt.Errorf("fetch: %w", err)
	}
	for _, s := range senders {
		mb.TopSenders = append(mb.TopSenders, *s)
	}
	sort.Slice(mb.TopSenders, func(i, j int) bool {
		a, b := mb.TopSenders[i], mb.TopSenders[j]
		return a.Count > b.Count || (a.Count == b.Count && a.Address < b.Address)
	})
	if len(mb.TopSenders) > topCount {
		mb.TopSenders = mb.TopSenders[:topCount]
	}
	return nil
}

// readRecent lists the newest recentCount messages in INBOX.
func readRecent(c *goimapclient.Client, mb *mailbox) error {
	st, err := c.Select("INBOX", true)
	if err != nil {
		return fmt.Errorf("examine INBOX: %w", err)
	}
	if st.Messages == 0 {
		return nil
	}
	first := uint32(1)
	if st.Messages > recentCount {
		first = st.Messages - recentCount + 1
	}
	set := new(goimap.SeqSet)
	set.AddRange(first, st.Messages)
	items := []goimap.FetchItem{goimap.FetchEnvelope, goimap.FetchInternalDate, goimap.FetchFlags, goimap.FetchBodyStructure}
	msgs, done := make(chan *goimap.Message, recentCount), make(chan error, 1)
	go func() { done <- c.Fetch(set, items, msgs) }()
	for m := range msgs {
		r := recentMessage{Date: m.InternalDate.UTC(), Unread: true, Attachments: hasAttachment(m.BodyStructure)}
		if m.Envelope != nil {
			r.Subject = m.Envelope.Subject
		}
		if from := firstFrom(m.Envelope); from != nil {
			r.FromName, r.FromAddress = from.PersonalName, strings.ToLower(from.Address())
		}
		for _, f := range m.Flags {
			switch f {
			case goimap.SeenFlag:
				r.Unread = false
			case goimap.FlaggedFlag:
				r.Flagged = true
			}
		}
		mb.Recent = append(mb.Recent, r)
	}
	if err := <-done; err != nil {
		return fmt.Errorf("fetch INBOX: %w", err)
	}
	sort.Slice(mb.Recent, func(i, j int) bool { return mb.Recent[i].Date.After(mb.Recent[j].Date) })
	return nil
}

func firstFrom(e *goimap.Envelope) *goimap.Address {
	if e == nil || len(e.From) == 0 {
		return nil
	}
	return e.From[0]
}

func hasAttachment(bs *goimap.BodyStructure) bool {
	if bs == nil {
		return false
	}
	if strings.EqualFold(bs.Disposition, "attachment") {
		return true
	}
	for _, p := range bs.Parts {
		if hasAttachment(p) {
			return true
		}
	}
	return false
}

// measureDisk sums gluon's message store (encrypted bodies) and its index
// (SQLite) under Bridge's data directory.
func measureDisk(dataDir string) *disk {
	base := filepath.Join(dataDir, "protonmail", "bridge-v3", "gluon", "backend")
	return &disk{
		MessageStoreBytes: du(filepath.Join(base, "store")),
		IndexBytes:        du(filepath.Join(base, "db")),
		MeasuredAt:        time.Now().UTC(),
	}
}

func du(root string) int64 {
	var n int64
	_ = filepath.WalkDir(root, func(_ string, d fs.DirEntry, err error) error {
		if err == nil && !d.IsDir() {
			if info, err := d.Info(); err == nil {
				n += info.Size()
			}
		}
		return nil
	})
	return n
}

package main

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestPreviewAndRollback(t *testing.T) {
	const host = "p.example.test"
	const site = "server {\n  listen 443 ssl;\n  server_name www.example.test;\n}\n"
	plan, err := nginxPlan(host, map[string][]byte{nginxMain: []byte("http {}\n"), "site.conf": []byte(site)})
	if err != nil {
		t.Fatal(err)
	}
	for _, s := range []string{host, internal, "listen 443 ssl;", "listen 127.0.0.1:8443 ssl proxy_protocol;", "default 127.0.0.1:8443;", "ssl_preread on;"} {
		if !strings.Contains(plan.preview, s) {
			t.Fatal(plan.preview)
		}
	}
	dir := t.TempDir()
	for i := range plan.edits {
		p := &plan.edits[i]
		p.path = filepath.Join(dir, filepath.Base(p.path))
		if err := os.WriteFile(p.path, p.before, 0600); err != nil {
			t.Fatal(err)
		}
	}
	approve := plan.digest()
	if plan.commit("", func(...string) error { t.Fatal("未经确认"); return nil }) == nil {
		t.Fatal("未经确认")
	}
	if err := os.WriteFile(plan.edits[1].path, []byte("changed"), 0600); err != nil {
		t.Fatal(err)
	}
	if plan.commit(approve, func(...string) error { t.Fatal("已过期"); return nil }) == nil {
		t.Fatal("接受了已过期的确认")
	}
	if err := os.WriteFile(plan.edits[1].path, plan.edits[1].before, 0600); err != nil {
		t.Fatal(err)
	}
	for _, fail := range []string{"-t", "-s", ""} {
		var commands []string
		err := plan.commit(approve, func(args ...string) error {
			commands = append(commands, strings.Join(args, " "))
			if args[0] == fail {
				return errors.New("模拟失败")
			}
			return nil
		})
		if (err == nil) != (fail == "") {
			t.Fatal(err)
		}
		for _, p := range plan.edits {
			data, err := os.ReadFile(p.path)
			want := p.before
			if fail == "" {
				want = p.after
			}
			if err != nil || !bytes.Equal(data, want) {
				t.Fatal("覆盖了原有配置", err)
			}
		}
		if fail == "" && strings.Join(commands, ",") != "-t,-s reload" {
			t.Fatal(commands)
		}
	}
	for _, conf := range []string{"http {}", "listen 443;", "listen 443 ssl;\nserver_name x.example.test\n  P.Example.Test;", "listen 443 ssl;\nstream {}", "listen 443 ssl proxy_protocol;"} {
		if _, err := nginxPlan(host, map[string][]byte{nginxMain: []byte(conf)}); err == nil {
			t.Fatal(conf)
		}
	}
}

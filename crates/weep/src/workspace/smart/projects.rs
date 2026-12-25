//! The C# and F# pack's rung 1, no language named: what a server that
//! finds no project by itself is told to load (`weep_lsp::projects`;
//! roslyn-ls' `solution/open` and `project/open`), once it is ready and
//! again when the workspace's index shows other projects; and the lines of
//! a server's log its row says to the user (`Server::logged`: roslyn-ls'
//! word that a project is not restored), each once a session; and the
//! servers that said so started again once a restore ended well.

use super::*;

impl Workspace {
    /// Tells the server at `ix` what to load from the workspace's index,
    /// when its program takes it (`Program::open_projects`) and what it
    /// would be told differs from what it was told.
    pub(super) fn open_projects(&mut self, ix: usize) {
        let Some(server) = self.smart.servers.get(ix) else {
            return;
        };
        let Some(open) = server.opens.filter(|_| server.ready && !server.exited) else {
            return;
        };
        let index = &self.file_index;
        let files = index.entries().iter().map(|rel| index.absolute(rel));
        // Rung 5: the solution the user chose (a workspace setting, read
        // from its file: this runs where no settings are at hand).
        let chosen = weep_settings::workspace::read(&self.root)
            .ok()
            .and_then(|layer| {
                layer
                    .get(crate::pack::solution_key())
                    .and_then(|v| v.as_str())
                    .map(|rel| self.root.join(rel))
            });
        let Some((method, params)) =
            weep_lsp::projects::opening_chosen(open, &server.root, files, chosen.as_deref())
        else {
            return;
        };
        let told = (method, params);
        if server.opened.as_ref() == Some(&told) {
            return;
        }
        let server = &mut self.smart.servers[ix];
        server.client.notify_raw(told.0, told.1.clone());
        server.opened = Some(told);
    }

    /// The workspace's index was read again: every server that is told
    /// its projects hears of new ones.
    pub(in crate::workspace) fn projects_indexed(&mut self) {
        for ix in 0..self.smart.servers.len() {
            self.open_projects(ix);
        }
    }

    /// A list hosted in the place of the declarations' list
    /// ([`Workspace::show_list`]'s overlay), its events its maker's.
    pub(in crate::workspace) fn host_list(&mut self, popup: Entity<ListPopup>) {
        self.smart.list = Some(popup);
        self.smart.list_targets.clear();
    }

    /// Whether `popup` is the list hosted now.
    pub(in crate::workspace) fn list_hosted(&self, popup: &Entity<ListPopup>) -> bool {
        self.smart.list.as_ref() == Some(popup)
    }

    pub(in crate::workspace) fn unhost_list(&mut self) {
        self.smart.list = None;
    }

    /// A line of the server's log, said to the user when its row says so,
    /// once a session for each of the row's entries.
    pub(super) fn server_logged(&mut self, ix: usize, line: &str, cx: &mut Context<Self>) {
        let server = &self.smart.servers[ix];
        let (row, root) = (server.row, server.root.clone());
        if row.logged.is_empty() {
            return;
        }
        let Some((entry, says)) = weep_lsp::servers::logged(row, line, &root) else {
            return;
        };
        let name = server.client.name().to_string();
        // Each project it names is remembered, the first one is said.
        self.not_restored(row.id, &says);
        if !self.smart.logged.insert((row.id, entry.starts)) {
            return;
        }
        // Rung 5: a project not restored is said with the Restore offer.
        if self.offer_restore(Level::Warning, name.clone().into(), &says, cx) {
            return;
        }
        // WEEP's own words for a log line say what to do about it: shown
        // whole, as a card cut at three lines would lose the ways out.
        self.notifications.update(cx, |n, cx| {
            let id = n.push(Level::Warning, name, Some(says), cx);
            n.show_whole(id);
        });
    }

    /// A notification of the server's own that names a project it loaded
    /// which lacks what it needs (`Server::project_said`: FsAutoComplete's
    /// project that was never restored), said once a session for each
    /// project, with the Restore offer where its build tool is here.
    pub(super) fn server_project_said(
        &mut self,
        ix: usize,
        method: &str,
        params: &serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let server = &self.smart.servers[ix];
        if server.row.project_said.is_none() {
            return;
        }
        let Some((project, says)) =
            weep_lsp::servers::project_said(server.row, method, params, &server.root, &|p| {
                !p.exists()
            })
        else {
            return;
        };
        if !self.smart.projects_said.insert(project) {
            return;
        }
        let (row, name) = (server.row.id, server.client.name().to_string());
        self.not_restored(row, &says);
        if !self.offer_restore(Level::Warning, name.clone().into(), &says, cx) {
            self.notify(Level::Warning, name, Some(says), cx);
        }
    }

    /// The server of `row` says (`says`, WEEP's words) that a project is
    /// not restored: remembered with what a restore had left of it by then,
    /// the first time it says so.
    fn not_restored(&mut self, row: &'static str, says: &str) {
        if let Some(project) = weep_run::dotnet::restore_target(says) {
            self.smart
                .unrestored
                .entry((row, project))
                .or_insert_with_key(|(_, project)| weep_run::dotnet::restore_result(project));
        }
    }

    /// A command WEEP ran that restores ended well: the servers that had
    /// said of a project that it is not restored start again where that
    /// project is restored now, and may say so of another. One that
    /// restored something else restarts nothing. roslyn-ls
    /// 5.7.0 kept a restored project's errors for the 90 seconds it was
    /// watched, told of the project again or not; it follows
    /// `project.assets.json` only for a client that watches every file for
    /// it, which WEEP is not (a closed file another program changed is
    /// told to no server).
    pub(in crate::workspace) fn servers_after_restore(
        &mut self,
        command: &weep_run::Command,
        cx: &mut Context<Self>,
    ) {
        let rows: std::collections::HashSet<&'static str> = self
            .smart
            .unrestored
            .iter()
            .filter(|((_, project), left)| {
                weep_run::dotnet::restored_since(project, **left, &command.args, &command.cwd)
            })
            .map(|((row, _), _)| *row)
            .collect();
        if rows.is_empty() || !self.smart.enabled {
            return;
        }
        // A server that starts again names what it still lacks.
        self.smart
            .unrestored
            .retain(|(row, _), _| !rows.contains(row));
        self.smart.logged.retain(|(row, _)| !rows.contains(row));
        self.smart.projects_said.clear();
        let stale: Vec<usize> = (0..self.smart.servers.len())
            .filter(|&ix| {
                let server = &self.smart.servers[ix];
                !server.exited && rows.contains(server.row.id)
            })
            .collect();
        for ix in stale {
            self.stop_server_because(ix, "a project was restored", cx);
        }
        for doc in self.documents.clone() {
            self.smart_document_opened(&doc, cx);
        }
        cx.notify();
    }
}

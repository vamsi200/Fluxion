use std::{
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Context;
use egui::Color32;
use k8s_openapi::api::core::v1::Pod;
use kube::{
    Api, Client,
    api::{AttachParams, AttachedProcess},
};
use portable_pty::CommandBuilder;
use termwiz::escape::{Action, parser::Parser};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
    task::JoinHandle,
};
use wezterm_term::{Terminal, TerminalConfiguration, TerminalSize, color::ColorPalette};

static NEXT_TERMINAL_ID: AtomicU64 = AtomicU64::new(1);

pub struct LocalSession {
    pub pair: portable_pty::PtyPair,
    pub child: Box<dyn portable_pty::Child + Send + Sync>,
    pub exited: bool,
}

impl Drop for LocalSession {
    fn drop(&mut self) {
        if !self.exited {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub struct PodSession {
    pub process: AttachedProcess,
    pub input_task: JoinHandle<anyhow::Result<()>>,
    pub output_task: JoinHandle<anyhow::Result<()>>,
    pub exited: bool,
}

impl Drop for PodSession {
    fn drop(&mut self) {
        self.input_task.abort();
        self.output_task.abort();
        self.process.abort();
    }
}

pub enum Session {
    Local(LocalSession),
    Pod(PodSession),
}

pub struct Term {
    pub terminal: Terminal,
    pub reader: mpsc::Receiver<Vec<Action>>,
    pub size: TerminalSize,
    pub session: Session,
    id: egui::Id,
}

impl Drop for Term {
    fn drop(&mut self) {
        self.reader.close();
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Config {
    bg: Color32,
    fg: Color32,
}

impl Config {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            bg: Color32::BLACK,
            fg: Color32::GREEN,
        })
    }
}

impl TerminalConfiguration for Config {
    fn color_palette(&self) -> ColorPalette {
        ColorPalette::default()
    }
}

struct TerminalWriter {
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl Write for TerminalWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }

        self.tx
            .send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "pod shell input closed"))?;

        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Term {
    fn next_id() -> egui::Id {
        egui::Id::new((
            "fluxion-terminal",
            NEXT_TERMINAL_ID.fetch_add(1, Ordering::Relaxed),
        ))
    }

    pub fn local(command: &str) -> anyhow::Result<Self> {
        let command = CommandBuilder::new(command);
        let pty_system = portable_pty::native_pty_system();

        let pair = pty_system.openpty(portable_pty::PtySize::default())?;

        let reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let child = pair.slave.spawn_command(command)?;

        let session = LocalSession {
            pair,
            child,
            exited: false,
        };

        let terminal = Terminal::new(
            TerminalSize::default(),
            Config::new(),
            "Fluxion",
            "1.0",
            writer,
        );

        let (sender, receiver) = mpsc::channel::<Vec<Action>>(1024);

        std::thread::Builder::new()
            .name("fluxion-local-terminal".into())
            .spawn(move || {
                let mut reader = io::BufReader::new(reader);
                let mut parser = Parser::new();
                let mut buf = [0; 4096];

                loop {
                    let len = match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(len) => len,
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                            continue;
                        }
                        Err(_) => break,
                    };

                    let actions = parser.parse_as_vec(&buf[..len]);

                    if actions.is_empty() {
                        continue;
                    }

                    if sender.blocking_send(actions).is_err() {
                        break;
                    }
                }
            })?;

        Ok(Self {
            terminal,
            reader: receiver,
            size: TerminalSize::default(),
            session: Session::Local(session),
            id: Self::next_id(),
        })
    }

    pub async fn pod(
        client: Client,
        namespace: &str,
        pod: &str,
        container: &str,
        shell: &str,
    ) -> anyhow::Result<Self> {
        let pods: Api<Pod> = Api::namespaced(client, namespace);

        let params = AttachParams::interactive_tty().container(container);

        let process = pods.exec(pod, [shell], &params).await?;
        Self::from_pod_process(process)
    }

    pub fn from_pod_process(mut process: AttachedProcess) -> anyhow::Result<Self> {
        let Some(mut stdout) = process.stdout() else {
            process.abort();
            return anyhow::bail!("pod shell stdout unavailable");
        };

        let Some(mut stdin) = process.stdin() else {
            process.abort();
            return anyhow::bail!("pod shell stdin unavailable");
        };

        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let (sender, receiver) = mpsc::channel::<Vec<Action>>(1024);

        let terminal = Terminal::new(
            TerminalSize::default(),
            Config::new(),
            "Fluxion",
            "1.0",
            Box::new(TerminalWriter { tx }),
        );

        let input_task = tokio::spawn(async move {
            while let Some(bytes) = rx.recv().await {
                stdin
                    .write_all(&bytes)
                    .await
                    .context("writing to pod shell")?;

                stdin.flush().await.context("flushing pod shell input")?;
            }

            Ok(())
        });

        let output_task = tokio::spawn(async move {
            let mut parser = Parser::new();
            let mut buf = [0; 4096];

            loop {
                let len = stdout
                    .read(&mut buf)
                    .await
                    .context("reading pod shell output")?;

                if len == 0 {
                    break;
                }

                let actions = parser.parse_as_vec(&buf[..len]);

                if actions.is_empty() {
                    continue;
                }

                if sender.send(actions).await.is_err() {
                    break;
                }
            }

            Ok(())
        });

        Ok(Self {
            terminal,
            reader: receiver,
            size: TerminalSize::default(),
            session: Session::Pod(PodSession {
                process,
                input_task,
                output_task,
                exited: false,
            }),
            id: Self::next_id(),
        })
    }

    pub fn id(&self) -> egui::Id {
        self.id
    }

    pub fn has_exited(&mut self) -> bool {
        match &mut self.session {
            Session::Local(session) => {
                if session.exited {
                    return true;
                }

                match session.child.try_wait() {
                    Ok(Some(_)) => {
                        session.exited = true;
                        true
                    }
                    Ok(None) => false,
                    Err(error) => {
                        log::error!("failed to check terminal process: {error}");
                        false
                    }
                }
            }
            Session::Pod(session) => {
                session.exited || (session.output_task.is_finished() && self.reader.is_empty())
            }
        }
    }

    pub fn kill(&mut self) {
        self.reader.close();

        match &mut self.session {
            Session::Local(session) => {
                if !session.exited {
                    if let Err(error) = session.child.kill() {
                        log::error!("failed to stop local terminal: {error}");
                    }
                }
            }
            Session::Pod(session) => {
                session.input_task.abort();
                session.output_task.abort();
                session.process.abort();
            }
        }
    }
}

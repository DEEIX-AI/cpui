# Desktop integration

English | [简体中文](zh-CN/desktop.md)

The optional `cpui-desktop` crate gives a desktop program what the system offers beyond a window.
It is for applications that keep one window for any number of launches: an editor that opens a
second file in the window already there, or a tool that comes forward when started again.

| Feature | What it does |
|---|---|
| `SingleInstance` | Keeps an application to one running process, and hands the arguments of a later launch to it |

| Platform | How the running instance is found | Requirements |
|---|---|---|
| macOS, Linux and BSD | A lock on a file and a Unix socket, in the user's own directory | None |
| Windows | A named pipe that other users cannot write to | None |
| Android, iOS, the web | Not needed: the system runs one instance, and `acquire` always holds it | None |

## 1. Setup

```toml
[dependencies]
cpui = "0.2.1"
cpui-desktop = "0.2.1"
```

## 2. One instance

Call `SingleInstance::acquire` first in `main`, with a name for the application. It either makes
this process the instance, or hands this launch's arguments to the instance that is, and tells
which:

```rust,no_run
use cpui::{App, AppControl, Options, Ui, Window};
use cpui_desktop::{Acquired, SingleInstance};

struct Notes {
    instance: SingleInstance,
    opened: Vec<String>,
}

impl App for Notes {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        for path in &self.opened {
            ui.text(path);
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        self.instance.wake_with(app.waker());
        for activation in self.instance.activations() {
            let paths = activation.args().iter().map(|arg| arg.to_string_lossy());
            self.opened.extend(paths.map(String::from));
            app.focus_window(Window::MAIN);
        }
    }
}

fn main() -> Result<(), cpui::Error> {
    let instance = match SingleInstance::acquire("com.example.notes") {
        Ok(Acquired::Held(instance)) => instance,
        // Another instance runs and has the arguments: nothing left to do here.
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(error) => panic!("cannot tell whether another instance runs: {error}"),
    };
    cpui::run(Options::new("Notes"), Notes { instance, opened: Vec::new() })
}
```

- The name identifies the application, so every launch of it must use the same one, and no other
  application may. Reverse a domain you own, as in `com.example.notes`. The name is the user's:
  another user running the application is another instance.
- Call `acquire` before anything opens a window, so that a launch that is turned away leaves no
  trace. Keep the `SingleInstance` for as long as the program runs: dropping it lets the next
  launch take its place.
- To restart the application, drop the `SingleInstance` before starting the new process, as
  below. Started sooner, the new process finds the old one still holding the name, hands its
  arguments over to it and exits, and the application is gone once the old one quits.
- The system takes the claim back when the process ends, however it ends. A crash leaves nothing
  that stops the next launch.

A restart:

```rust,no_run
use cpui::AppControl;
use cpui_desktop::SingleInstance;

fn restart(app: &mut AppControl<'_>, instance: &mut Option<SingleInstance>) -> std::io::Result<()> {
    // Let go of the name first: the new process would hand its arguments to this one and exit.
    drop(instance.take());
    let program = std::env::current_exe()?;
    std::process::Command::new(program).args(std::env::args_os().skip(1)).spawn()?;
    app.quit();
    Ok(())
}
```

## 3. What a later launch hands over

A launch that finds an instance running sends it the arguments it was started with, without the
program's own name, and the directory it was started in. The instance reads them in
`App::update`, which runs when `wake_with`'s waker is woken:

- `instance.wake_with(app.waker())` may be called on every run of `update`: the first waker is
  kept. Without it, nothing wakes `update` when a launch arrives, and it is read only when
  something else runs it.
- `instance.activations()` returns the launches since the last call, oldest first, each as an
  `Activation` with `args()` and `cwd()`. Those that arrived before the first `wake_with` are
  returned too.
- A path among the arguments is relative to `cwd()`: join them before opening, as
  `activation.cwd().join(arg)`, which leaves an absolute path as it is.
- Arguments are kept as the system holds them, so a file name that is not UTF-8 arrives intact.

An application that takes options as well as files can hand over only the files, with
`SingleInstance::acquire_with(name, files)` in place of `acquire(name)`.

Bringing the window forward is the application's: call `app.focus_window(Window::MAIN)` as above,
which also shows a window the application hid, as one in the tray. On Windows, the launch lets
the instance come to the front, which the system otherwise refuses to a process that has not had
the user's last input.

## 4. When the instance cannot be told

`acquire` returns an error in two cases, and the application decides whether to run anyway:

- `Error::Unavailable` when the system gives no place to keep the claim: no directory the user
  can write to, or a pipe the system refuses.
- `Error::Unreachable` when an instance holds the name but did not take the arguments: it did
  not answer within a few seconds, as one that hangs, or it runs elevated on Windows and this
  launch does not.

Running on loses the guarantee of one instance, which is better for most applications than not
starting. Show the error in the window, or in the log.

## 5. Platforms

### macOS

Opening an application again from Finder or the Dock brings the running one forward without
starting a second process, so `SingleInstance` matters for programs started from a terminal, a
script or a file manager that runs the executable. Files opened with "Open With" or dropped on
the Dock icon reach the application as system events, not as arguments, and are not reported
here.

### Windows

The pipe's name includes the user's name, and the pipe refuses other machines. It has the
system's default access, which lets other users read it but not write to it; administrators and
the system itself can write to it.

An elevated instance does not take a launch that is not elevated, even from the same user: that
launch gets `Error::Unreachable`, and a person must close one of the two. The other way round
works, an elevated launch hands over to a normal instance. Letting a normal process send
arguments to an elevated one would cross the boundary the elevation is for.

Pipe names are shared by every user of the machine. On a machine several people use at once,
another user can open the pipe, which holds up a launch for a few seconds, or make a pipe of the
same name before the application starts, which a launch then hands its arguments to. The
single instance guards against starting twice, not against another user of the same machine.

### Linux and BSD

The files are in `$XDG_RUNTIME_DIR`, which the system makes for each user, or else in a
directory `cpui-<user id>` in the temporary directory, which is made readable by the user alone.
Either is refused if it is not the user's, or if others can enter it. A lock file stays in it
after the process ends; it is empty, and the next launch uses it again.

On Wayland a window takes focus only from the user's own action, so `app.focus_window` there asks
for attention, as a flash in the task bar, and does not bring the window forward.

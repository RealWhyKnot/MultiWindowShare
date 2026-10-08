using System.Windows.Forms;
using MultiWindowShare.App;
using MultiWindowShare.Audio;
using MultiWindowShare.Capture;
using MultiWindowShare.Core;

namespace MultiWindowShare.UI;

internal sealed class MainForm : Form
{
    private const int AudioCheckMs = 2000;

    private readonly WindowPicker _picker = new() { Dock = DockStyle.Fill };
    private readonly ComboBox _sink = new() { Dock = DockStyle.Fill, DropDownStyle = ComboBoxStyle.DropDownList };
    private readonly ComboBox _resolution = new() { Width = 150, DropDownStyle = ComboBoxStyle.DropDownList };
    private readonly Button _start = new() { Text = "Start", Width = 90 };
    private readonly Label _status = new() { Dock = DockStyle.Fill };
    private readonly LinkLabel _updateLink = new() { AutoSize = true, Anchor = AnchorStyles.Right, Margin = new Padding(3, 0, 6, 0) };
    private readonly System.Windows.Forms.Timer _audioCheck = new() { Interval = AudioCheckMs };
    private readonly AppSettings _settings = AppSettings.Load();
    private readonly HashSet<IntPtr> _audioWarned = [];
    private OutputWindow? _output;
    private AudioShare? _audio;
    private string _audioStatus = string.Empty;
    private bool _loadingSinks;
    private GithubRelease? _pendingUpdate;
    private bool _closing;

    public MainForm()
    {
        Text = "MultiWindowShare";
        Icon = AppIcon.Value;
        ClientSize = new Size(560, 524);
        StartPosition = FormStartPosition.CenterScreen;
        RestoreGeometry();

        var layout = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1, RowCount = 7, Padding = new Padding(10) };
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 24));
        layout.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 24));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 30));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 40));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 64));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 20));

        layout.Controls.Add(new Label { Text = "Windows to share (toggle any time, even mid-share)", Dock = DockStyle.Fill }, 0, 0);
        layout.Controls.Add(_picker, 0, 1);
        layout.Controls.Add(new Label { Text = "Audio sink (a virtual cable keeps the mix silent locally)", Dock = DockStyle.Fill }, 0, 2);
        layout.Controls.Add(_sink, 0, 3);

        var buttons = new FlowLayoutPanel { Dock = DockStyle.Fill, FlowDirection = FlowDirection.RightToLeft };
        buttons.Controls.Add(_start);
        buttons.Controls.Add(_resolution);
        buttons.Controls.Add(new Label { Text = "Stream resolution", AutoSize = true, Margin = new Padding(3, 8, 3, 0) });
        layout.Controls.Add(buttons, 0, 4);
        layout.Controls.Add(_status, 0, 5);
        layout.Controls.Add(_updateLink, 0, 6);

        Controls.Add(layout);

        _start.Click += (_, _) => ToggleShare();
        string version = $"Version {Updater.VersionText.Split('+')[0]}. ";
        _updateLink.Text = version + "Check for updates";
        _updateLink.LinkArea = new LinkArea(version.Length, _updateLink.Text.Length - version.Length);
        _updateLink.LinkClicked += (_, _) => CheckForUpdate();
        _picker.TargetChecked += OnTargetChecked;
        _picker.TargetUnchecked += hwnd =>
        {
            _output?.RemoveSource(hwnd);
            SyncAudio(warn: true);
        };
        _audioCheck.Tick += (_, _) => CheckAudio();
        _sink.DropDown += (_, _) => LoadAudioSinks();
        _sink.SelectedIndexChanged += (_, _) => OnSinkChanged();

        LoadAudioSinks();
        LoadResolutions();
        ShowStatus();
    }

    private void LoadResolutions()
    {
        (string Name, int Width, int Height)[] boxes =
        [
            ("720p", 1280, 720),
            ("1080p", 1920, 1080),
            ("1440p", 2560, 1440),
            ("4K", 3840, 2160),
        ];

        foreach ((string name, int width, int height) in boxes)
        {
            _resolution.Items.Add(new StreamBox(name, width, height));
        }

        int saved = Array.FindIndex(boxes, b => b.Width == _settings.CanvasWidth && b.Height == _settings.CanvasHeight);
        _resolution.SelectedIndex = saved >= 0 ? saved : Array.FindIndex(boxes, b => b.Name == "1080p");
        if (_resolution.SelectedItem is StreamBox selected)
        {
            _settings.CanvasWidth = selected.Width;
            _settings.CanvasHeight = selected.Height;
        }

        _resolution.SelectedIndexChanged += (_, _) =>
        {
            if (_resolution.SelectedItem is StreamBox box)
            {
                _settings.CanvasWidth = box.Width;
                _settings.CanvasHeight = box.Height;
                _settings.Save();
                _output?.SetStreamBox(box.Width, box.Height);
            }
        };
    }

    private void LoadAudioSinks()
    {
        string? current = (_sink.SelectedItem as AudioEndpoint)?.Id ?? _settings.SinkDeviceId;
        IReadOnlyList<AudioEndpoint> endpoints = AudioEndpoints.Render();
        int selected = current is null && endpoints.Count > 0 ? 0 : -1;
        _loadingSinks = true;
        try
        {
            _sink.BeginUpdate();
            _sink.Items.Clear();
            for (int i = 0; i < endpoints.Count; i++)
            {
                _sink.Items.Add(endpoints[i]);
                if (endpoints[i].Id == current)
                {
                    selected = i;
                }
            }

            _sink.SelectedIndex = selected;
            _sink.EndUpdate();
        }
        finally
        {
            _loadingSinks = false;
        }
    }

    private void OnSinkChanged()
    {
        if (_loadingSinks)
        {
            return;
        }

        if (_sink.SelectedItem is AudioEndpoint endpoint)
        {
            _settings.SinkDeviceId = endpoint.Id;
            _settings.Save();
        }

        if (_output is not null)
        {
            StopAudio();
            StartAudio();
        }
        else
        {
            ShowStatus();
        }
    }

    private void ToggleShare()
    {
        if (_output is not null)
        {
            _output.Close();
            return;
        }

        IReadOnlyList<CaptureTarget> targets = _picker.CheckedTargets;
        if (targets.Count == 0)
        {
            MessageBox.Show(this, "Pick at least one window.", "MultiWindowShare");
            return;
        }

        var output = new OutputWindow(targets, _settings.CanvasWidth, _settings.CanvasHeight);
        output.SourceClosed += hwnd =>
        {
            _picker.SetChecked(hwnd, false);
            SyncAudio(warn: false);
        };
        output.CanvasResized += (_, _) => ShowStatus();
        output.Closed += error =>
        {
            _output = null;
            _audioCheck.Stop();
            StopAudio();
            _start.Text = "Start";
            _updateLink.Enabled = true;
            ShowStatus();
            if (error is not null)
            {
                MessageBox.Show(this, error, "MultiWindowShare", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }

            OfferUpdate();
        };
        _output = output;
        _start.Text = "Stop";
        _updateLink.Enabled = false;
        _audioWarned.Clear();

        IReadOnlyList<string> failed;
        try
        {
            failed = output.Open();
        }
        catch (Exception ex)
        {
            output.Close($"Could not start capture: {ex.Message}");
            return;
        }

        StartAudio();
        _audioCheck.Start();
        if (failed.Count > 0)
        {
            MessageBox.Show(this, $"Could not capture:\n{string.Join('\n', failed)}", "MultiWindowShare",
                MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }
    }

    private void ShowStatus()
    {
        if (_output is not null)
        {
            _status.Text = $"Sharing {_output.CanvasWidth}x{_output.CanvasHeight} off-screen. {_audioStatus}\n"
                + $"In Discord, share the window \"{OutputWindow.Title}\" with sound on.";
        }
        else if (_sink.SelectedItem is not AudioEndpoint endpoint)
        {
            _status.Text = "Tick the windows to share, then press Start. Pick an audio sink to send their sound too.";
        }
        else
        {
            _status.Text = "Tick the windows to share, then press Start." + (endpoint.IsVirtual
                ? string.Empty
                : $"\n{endpoint.Name} is a speaker. The mix would play out loud on top of the apps themselves; pick a virtual cable to keep it silent.");
        }
    }

    private void CheckAudio()
    {
        if (_output is null)
        {
            return;
        }

        if (_audio is null)
        {
            StartAudio();
        }
        else
        {
            SyncAudio(warn: false);
        }
    }

    private void StartAudio()
    {
        if (_sink.SelectedItem is not AudioEndpoint endpoint)
        {
            _audioStatus = "No sound: pick an audio sink below the window list.";
            ShowStatus();
            return;
        }

        try
        {
            var audio = new AudioShare(endpoint.Id);
            audio.Stopped += reason => OnAudioStopped(audio, reason);
            _audio = audio;
        }
        catch (Exception ex)
        {
            _audioStatus = $"No sound: {endpoint.Name} could not be opened, {AudioShare.Describe(ex)}. Retrying.";
            ShowStatus();
            return;
        }

        SyncAudio(warn: true);
    }

    private void SyncAudio(bool warn)
    {
        if (_audio is null)
        {
            return;
        }

        IReadOnlyDictionary<IntPtr, string> problems = _audio.Follow(_picker.CheckedTargets);
        string[] fresh = [.. problems.Where(p => _audioWarned.Add(p.Key)).Select(p => p.Value)];
        _audioWarned.IntersectWith(problems.Keys);

        int count = _audio.SourceCount;
        bool isVirtual = _sink.SelectedItem is AudioEndpoint { IsVirtual: true };
        _audioStatus = $"Sound from {count} app{(count == 1 ? string.Empty : "s")} into {_audio.DeviceName}."
            + (isVirtual ? string.Empty : " That device is a speaker, and the mix plays out loud next to the apps themselves.")
            + (problems.Count == 0 ? string.Empty : $" No sound from {problems.Count} window{(problems.Count == 1 ? string.Empty : "s")}: {string.Join("; ", problems.Values)}");
        ShowStatus();
        if (warn && fresh.Length > 0)
        {
            MessageBox.Show(this, $"No sound from:\n{string.Join('\n', fresh)}", "MultiWindowShare",
                MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }
    }

    private void StopAudio()
    {
        _audio?.Dispose();
        _audio = null;
    }

    private void OnAudioStopped(AudioShare audio, string reason)
    {
        if (audio != _audio)
        {
            return;
        }

        StopAudio();
        _audioStatus = $"Sound stopped: {reason}. Retrying.";
        ShowStatus();
    }

    private void OnTargetChecked(CaptureTarget target)
    {
        if (_output is null)
        {
            return;
        }

        try
        {
            _output.AddSource(target);
        }
        catch (Exception ex)
        {
            _picker.SetChecked(target.Handle, false);
            MessageBox.Show(this, $"Could not capture {target.Title}: {ex.Message}", "MultiWindowShare");
            return;
        }

        SyncAudio(warn: true);
    }

    private void RestoreGeometry()
    {
        if (_settings.MainWindowWidth <= 0)
        {
            return;
        }

        var bounds = new Rectangle(_settings.MainWindowX, _settings.MainWindowY, _settings.MainWindowWidth, _settings.MainWindowHeight);
        if (Screen.AllScreens.Any(s => s.WorkingArea.IntersectsWith(bounds)))
        {
            StartPosition = FormStartPosition.Manual;
            Bounds = bounds;
        }
    }

    protected override async void OnShown(EventArgs e)
    {
        base.OnShown(e);
        try
        {
            await Updater.CleanUpAsync();
            if (!_settings.UpdateCheck)
            {
                return;
            }

            _pendingUpdate = await Updater.FindAsync(_settings.SkippedUpdate);
        }
        catch (Exception)
        {
            return;
        }

        OfferUpdate();
    }

    private async void CheckForUpdate()
    {
        if (!ReleaseVersion.TryParse(Updater.VersionText, out ReleaseVersion current) || current.Channel == ReleaseChannel.Dev)
        {
            MessageBox.Show(this, "This is a development build, so it doesn't update itself.", "MultiWindowShare");
            return;
        }

        _updateLink.Enabled = false;
        try
        {
            _pendingUpdate = await Updater.FindAsync(skippedTag: null);
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, $"Could not check for updates: {ex.Message}", "MultiWindowShare",
                MessageBoxButtons.OK, MessageBoxIcon.Warning);
            return;
        }
        finally
        {
            _updateLink.Enabled = _output is null;
        }

        if (_pendingUpdate is null)
        {
            MessageBox.Show(this, $"You have the latest version, {current}.", "MultiWindowShare");
            return;
        }

        OfferUpdate();
    }

    private void OfferUpdate()
    {
        if (_pendingUpdate is not { } release || _output is not null || _closing || IsDisposed)
        {
            return;
        }

        _pendingUpdate = null;
        switch (UpdateDialog.Show(this, release, out string? downloaded))
        {
            case UpdateAnswer.Skip:
                _settings.SkippedUpdate = release.TagName;
                _settings.Save();
                break;
            case UpdateAnswer.Downloaded:
                try
                {
                    Updater.Apply(downloaded!);
                }
                catch (Exception ex)
                {
                    MessageBox.Show(this, $"Could not install the update: {ex.Message}", "MultiWindowShare",
                        MessageBoxButtons.OK, MessageBoxIcon.Warning);
                    return;
                }

                Close();
                break;
        }
    }

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        _closing = true;
        _output?.Close();
        _audioCheck.Stop();
        Rectangle bounds = WindowState == FormWindowState.Normal ? Bounds : RestoreBounds;
        _settings.MainWindowX = bounds.X;
        _settings.MainWindowY = bounds.Y;
        _settings.MainWindowWidth = bounds.Width;
        _settings.MainWindowHeight = bounds.Height;
        _settings.Save();
        base.OnFormClosing(e);
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing)
        {
            _audioCheck.Dispose();
        }

        base.Dispose(disposing);
    }

    private sealed record StreamBox(string Name, int Width, int Height)
    {
        public override string ToString() => $"{Name} ({Width}x{Height})";
    }
}

using System.Windows.Forms;
using MultiWindowShare.App;
using MultiWindowShare.Audio;
using MultiWindowShare.Capture;

namespace MultiWindowShare.UI;

internal sealed class MainForm : Form
{
    private readonly WindowPicker _picker = new() { Dock = DockStyle.Fill };
    private readonly ComboBox _sink = new() { Dock = DockStyle.Fill, DropDownStyle = ComboBoxStyle.DropDownList };
    private readonly ComboBox _resolution = new() { Width = 150, DropDownStyle = ComboBoxStyle.DropDownList };
    private readonly Button _start = new() { Text = "Start", Width = 90 };
    private readonly Label _status = new() { Dock = DockStyle.Fill, AutoEllipsis = true };
    private readonly AppSettings _settings = AppSettings.Load();
    private readonly HashSet<IntPtr> _audioWarned = [];
    private OutputWindow? _output;
    private AudioShare? _audio;
    private string _audioStatus = string.Empty;

    public MainForm()
    {
        Text = "MultiWindowShare";
        Icon = AppIcon.Value;
        ClientSize = new Size(560, 484);
        StartPosition = FormStartPosition.CenterScreen;
        RestoreGeometry();

        var layout = new TableLayoutPanel { Dock = DockStyle.Fill, ColumnCount = 1, RowCount = 6, Padding = new Padding(10) };
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 24));
        layout.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 24));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 30));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 40));
        layout.RowStyles.Add(new RowStyle(SizeType.Absolute, 24));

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

        Controls.Add(layout);

        _start.Click += (_, _) => ToggleShare();
        _picker.TargetChecked += OnTargetChecked;
        _picker.TargetUnchecked += hwnd =>
        {
            _output?.RemoveSource(hwnd);
            SyncAudio();
        };

        LoadAudioSinks();
        LoadResolutions();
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
        int selected = 0;
        IReadOnlyList<AudioEndpoint> endpoints = AudioEndpoints.Render();
        for (int i = 0; i < endpoints.Count; i++)
        {
            _sink.Items.Add(endpoints[i]);
            if (endpoints[i].Id == _settings.SinkDeviceId)
            {
                selected = i;
            }
        }

        if (_sink.Items.Count > 0)
        {
            _sink.SelectedIndex = selected;
        }

        _sink.SelectedIndexChanged += (_, _) =>
        {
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
        };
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

        if (_sink.SelectedItem is AudioEndpoint endpoint)
        {
            _settings.SinkDeviceId = endpoint.Id;
            _settings.Save();
        }

        var output = new OutputWindow(targets, _settings.CanvasWidth, _settings.CanvasHeight);
        output.SourceClosed += hwnd =>
        {
            _picker.SetChecked(hwnd, false);
            SyncAudio();
        };
        output.CanvasResized += (_, _) => ShowSharing();
        output.Closed += error =>
        {
            _output = null;
            StopAudio();
            _start.Text = "Start";
            _status.Text = string.Empty;
            if (error is not null)
            {
                MessageBox.Show(this, error, "MultiWindowShare", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
        };
        _output = output;
        _start.Text = "Stop";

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
        if (failed.Count > 0)
        {
            MessageBox.Show(this, $"Could not capture:\n{string.Join('\n', failed)}", "MultiWindowShare",
                MessageBoxButtons.OK, MessageBoxIcon.Warning);
        }
    }

    private void ShowSharing()
    {
        if (_output is not null)
        {
            _status.Text = $"Sharing {_output.CanvasWidth}x{_output.CanvasHeight} off-screen, {_audioStatus}. In Discord, share the window \"{OutputWindow.Title}\" with sound on.";
        }
    }

    private void StartAudio()
    {
        _audioWarned.Clear();
        if (_sink.SelectedItem is not AudioEndpoint endpoint)
        {
            _audioStatus = "no sound: no playback device to send it to";
            ShowSharing();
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
            _audioStatus = $"no sound: {ex.Message}";
            ShowSharing();
            return;
        }

        SyncAudio();
    }

    private void SyncAudio()
    {
        if (_audio is null)
        {
            return;
        }

        IReadOnlyDictionary<IntPtr, string> problems = _audio.Follow(_picker.CheckedTargets);
        string[] fresh = [.. problems.Where(p => _audioWarned.Add(p.Key)).Select(p => p.Value)];
        _audioWarned.IntersectWith(problems.Keys);
        int count = _audio.SourceCount;
        _audioStatus = $"sound from {count} app{(count == 1 ? string.Empty : "s")} into {_audio.DeviceName}";
        ShowSharing();
        if (fresh.Length > 0)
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
        _audioStatus = $"sound stopped: {reason}";
        ShowSharing();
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

        SyncAudio();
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

    protected override void OnFormClosing(FormClosingEventArgs e)
    {
        _output?.Close();
        Rectangle bounds = WindowState == FormWindowState.Normal ? Bounds : RestoreBounds;
        _settings.MainWindowX = bounds.X;
        _settings.MainWindowY = bounds.Y;
        _settings.MainWindowWidth = bounds.Width;
        _settings.MainWindowHeight = bounds.Height;
        _settings.Save();
        base.OnFormClosing(e);
    }

    private sealed record StreamBox(string Name, int Width, int Height)
    {
        public override string ToString() => $"{Name} ({Width}x{Height})";
    }
}

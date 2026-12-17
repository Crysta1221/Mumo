using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Threading;
using WixToolset.Mba.Core;

namespace Mumo.Setup;

public sealed class InstallerViewModel : INotifyPropertyChanged
{
    public const string PackageId = "MumoPackage";
    public const string InstallFolderVariable = "InstallFolder";
    public const string BundleVersionVariable = "MumoBundleVersion";

    private readonly MumoBootstrapper bootstrapper;
    private readonly SetupOptions options;
    private readonly Dispatcher dispatcher = Dispatcher.CurrentDispatcher;
    private readonly Version version;
    private readonly string? installedFolder;
    private IntPtr parent;
    private bool present;
    private bool related;
    private bool newer;
    private bool registered;
    private bool repair;
    private bool updating;
    private bool ready;
    private bool busy;
    private bool complete;
    private bool retry;
    private readonly HashSet<string> planned = new(StringComparer.OrdinalIgnoreCase);
    private bool custom;
    private bool termsAccepted;
    private string folder;
    private LaunchAction action;
    private string? lastError;

    internal InstallerViewModel(MumoBootstrapper bootstrapper, SetupOptions options)
    {
        this.bootstrapper = bootstrapper;
        this.options = options;
        installedFolder = InstallFolderResolver.Installed;
        folder = options.Folder ?? installedFolder ?? InstallFolderResolver.Default;
        version = new Version(bootstrapper.Engine.GetVariableString(BundleVersionVariable));
        StatusText = Text["detect"];
    }

    public event PropertyChangedEventHandler? PropertyChanged;
    public event EventHandler? CloseRequested;

    public IReadOnlyDictionary<string, string> Text => Ui.Text;
    public int ExitCode { get; private set; } = 1602;
    public bool CanLaunch => (action is LaunchAction.Install or LaunchAction.Repair) && present;
    public string StatusText { get; private set; }
    public int Progress { get; private set; }
    public string PrimaryActionText => Text[retry ? "retry" : complete ? "close" : Removing ? "uninstall" :
        updating ? "update" : repair ? "repair" : "install"];
    private bool FreshInstall => !Automatic && !Removing && !updating && !repair;
    public bool CanRunPrimaryAction => complete || (ready && !busy && (!FreshInstall || TermsAccepted));
    public bool TermsAccepted
    {
        get => termsAccepted;
        set
        {
            if (termsAccepted == value) return;
            termsAccepted = value;
            PropertyChanged?.Invoke(this, new(nameof(TermsAccepted)));
            PropertyChanged?.Invoke(this, new(nameof(CanRunPrimaryAction)));
        }
    }
    public bool CanClose => !busy;
    public Visibility InstallOptionsVisibility =>
        ready && !busy && !complete && FreshInstall ? Visibility.Visible : Visibility.Collapsed;
    public Visibility ReadyContentVisibility => !busy && !complete ? Visibility.Visible : Visibility.Collapsed;
    public Visibility BusyContentVisibility => busy ? Visibility.Visible : Visibility.Collapsed;
    public Visibility CompleteContentVisibility => complete ? Visibility.Visible : Visibility.Collapsed;
    public bool CustomSettingsVisible
    {
        get => custom;
        set { custom = value; Notify(); }
    }
    public string InstallFolder
    {
        get => folder;
        set { folder = value; PropertyChanged?.Invoke(this, new(nameof(InstallFolder))); }
    }
    private bool Removing => action == LaunchAction.Uninstall;
    private bool Automatic => options.Passive || options.Quiet;

    internal void Start(IntPtr windowHandle)
    {
        parent = windowHandle;
        bootstrapper.DetectPackageComplete += (_, e) =>
        {
            if (e.PackageId == PackageId) present = e.State == PackageState.Present;
        };
        bootstrapper.DetectRelatedBundle += (_, e) =>
        {
            if (!e.PerMachine && e.RelationType is RelationType.Upgrade or RelationType.Detect)
                Observe(e.Version);
        };
        bootstrapper.DetectRelatedMsiPackage += (_, e) =>
        {
            if (!e.PerMachine && e.PackageId == PackageId) Observe(e.Version);
        };
        bootstrapper.DetectComplete += (_, e) => Dispatch(() => Detected(e.Status));
        // WiX 4 can enumerate the same HKCU registration through both registry
        // views. A second uninstall would try to run an already-deleted bundle.
        bootstrapper.PlanRelatedBundleType += (_, e) =>
        {
            if (!planned.Add(e.BundleId)) e.Type = RelatedBundlePlanType.None;
        };
        bootstrapper.PlanPackageBegin += (_, e) =>
        {
            if (repair && action == LaunchAction.Install && e.PackageId == PackageId)
                e.State = RequestState.Repair;
        };
        bootstrapper.PlanComplete += (_, e) => Dispatch(() =>
        {
            if (e.Status < 0) Finish(e.Status, Text["failed"]);
            else bootstrapper.Engine.Apply(parent);
        });
        bootstrapper.Progress += (_, e) => Dispatch(() =>
        {
            Progress = Math.Max(Progress, Math.Min(99, e.OverallPercentage));
            PropertyChanged?.Invoke(this, new(nameof(Progress)));
        });
        bootstrapper.Error += (_, e) => lastError = e.ErrorMessage;
        bootstrapper.ApplyComplete += (_, e) =>
        {
            e.Action = BOOTSTRAPPER_APPLYCOMPLETE_ACTION.None;
            Dispatch(() => Applied(e.Status, e.Restart));
        };
        bootstrapper.Engine.Detect();
    }

    private void Observe(string value)
    {
        if (Version.TryParse(value, out var other))
        {
            related = true;
            newer |= other > version;
        }
    }

    private void Detected(int status)
    {
        if (status < 0) { Finish(status, Text["failed"]); return; }
        var requested = bootstrapper.Command.Action;
        registered = bootstrapper.Engine.GetVariableNumeric("WixBundleInstalled") != 0;
        // An older related bundle must still be allowed to unregister during an upgrade.
        if (requested == LaunchAction.Uninstall)
        {
            if (!registered) { Finish(1605, Text["missing"]); return; }
            action = LaunchAction.Uninstall;
        }
        else if (newer) { Finish(1638, Text["newer"]); return; }
        else if (requested == LaunchAction.Repair)
        {
            if (!registered) { Finish(1605, Text["missing"]); return; }
            repair = true;
            action = LaunchAction.Repair;
        }
        else
        {
            if (options.Update && !related && !registered && !present)
            {
                Finish(1605, Text["missing"]);
                return;
            }
            updating = related && !registered && !present;
            repair = (present != registered);
            // Re-running an unattended install is idempotent. Only an explicit
            // uninstall request or the full maintenance wizard may remove Mumo.
            action = registered && present && !Automatic ? LaunchAction.Uninstall : LaunchAction.Install;
        }
        ready = true;
        StatusText = "";
        if (Automatic) RunPrimaryAction();
        else Notify();
    }

    public void RunPrimaryAction()
    {
        if (!CanRunPrimaryAction) return;
        if (retry)
        {
            retry = complete = ready = present = related = newer = registered = repair = updating = false;
            planned.Clear();
            lastError = null;
            Progress = 0;
            StatusText = Text["detect"];
            Notify();
            Dispatch(() => bootstrapper.Engine.Detect());
            return;
        }
        if (complete) { CloseRequested?.Invoke(this, EventArgs.Empty); return; }
        if (!Removing)
        {
            try
            {
                folder = InstallFolderResolver.Normalize(folder);
                if ((registered || present || related) && installedFolder != null &&
                    !string.Equals(folder, InstallFolderResolver.Normalize(installedFolder), StringComparison.OrdinalIgnoreCase))
                {
                    Finish(87, Text["change"]);
                    return;
                }
            }
            catch (Exception error) when (error is ArgumentException or IOException or NotSupportedException)
            {
                if (Automatic || updating || repair) Finish(87, Text["invalid"]);
                else { StatusText = Text["invalid"]; Notify(); }
                return;
            }
            bootstrapper.Engine.SetVariableString(InstallFolderVariable, folder, false);
        }
        if (options.Update && registered && present)
        {
            Finish(0, Text["updated"]);
            return;
        }
        if ((present || updating) && RunningFromFolder())
        {
            if (Automatic) Finish(1618, Text["locked"]);
            else { StatusText = Text["locked"]; Notify(); }
            return;
        }
        busy = true;
        StatusText = Text[Removing ? "uninstalling" : updating ? "updating" :
            repair ? "repairing" : "installing"];
        Notify();
        bootstrapper.Engine.Plan(action);
    }

    private bool RunningFromFolder()
    {
        var path = Path.Combine(folder, "mumo.exe");
        foreach (var process in Process.GetProcessesByName("mumo"))
        {
            using (process)
            {
                try
                {
                    // The x86 bootstrapper cannot use Process.MainModule on the x64 app.
                    var name = new StringBuilder(1024);
                    int size = name.Capacity;
                    if (QueryFullProcessImageName(process.Handle, 0, name, ref size)
                        && string.Equals(name.ToString(), path, StringComparison.OrdinalIgnoreCase))
                        return true;
                }
                catch (Exception ex) when (ex is Win32Exception or InvalidOperationException)
                {
                    // A different user or an exiting process may be inaccessible.
                }
            }
        }
        return false;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern bool QueryFullProcessImageName(
        IntPtr process, int flags, StringBuilder name, ref int size);

    private void Applied(int status, ApplyRestart restart)
    {
        if (status < 0) { Finish(status, string.IsNullOrEmpty(lastError) ? Text["failed"] : lastError!); return; }
        present = !Removing;
        Progress = 100;
        if (restart != ApplyRestart.None) { Finish(3010, Text["restart"]); return; }
        Finish(0, Text[Removing ? "uninstalled" : updating ? "updated" : repair ? "repaired" : "installed"]);
    }

    private void Finish(int code, string message)
    {
        // Return the underlying Win32 code for HRESULT_FROM_WIN32 failures.
        ExitCode = ((uint)code >> 16) == 0x8007 ? code & 0xffff : code;
        busy = false;
        complete = true;
        retry = options.Update && !options.Quiet && ExitCode is not (0 or 3010);
        StatusText = message;
        if (ExitCode != 0) bootstrapper.Engine.Log(LogLevel.Standard, $"Setup result {ExitCode}: {message}");
        Notify();
        if (Automatic && !retry) CloseRequested?.Invoke(this, EventArgs.Empty);
    }

    private void Notify() => PropertyChanged?.Invoke(this, new(string.Empty));

    private void Dispatch(Action callback) => dispatcher.BeginInvoke(new Action(() =>
    {
        if (complete) return;
        try { callback(); }
        catch (Exception error)
        {
            bootstrapper.Engine.Log(LogLevel.Error, error.ToString());
            Finish(1603, Text["failed"]);
        }
    }));
}

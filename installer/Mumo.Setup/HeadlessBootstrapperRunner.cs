using System.Windows.Interop;
using System.Windows.Threading;

namespace Mumo.Setup;

internal static class HeadlessBootstrapperRunner
{
    // A related bundle must be able to unregister itself without a second wizard.
    public static void Run(InstallerViewModel model)
    {
        using var parent = new HwndSource(new HwndSourceParameters("Mumo.Setup.Headless", 0, 0)
        {
            WindowStyle = 0
        });
        var frame = new DispatcherFrame();
        model.CloseRequested += (_, _) => frame.Continue = false;
        model.Start(parent.Handle);
        Dispatcher.PushFrame(frame);
    }
}

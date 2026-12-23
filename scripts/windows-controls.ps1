Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes

function Wait-AppControl($process, [string] $id) {
    $filter = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty, $id)
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    do {
        Start-Sleep -Milliseconds 300
        $process.Refresh()
        if ($process.HasExited) { throw "App exited before showing $id." }
        if ($process.MainWindowHandle -eq 0) { continue }
        $window = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
        if (!$window -or $window.Current.ProcessId -ne $process.Id) { continue }
        $item = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $filter)
        if ($item -and $item.Current.IsEnabled) { return $item }
    } while ([DateTime]::UtcNow -lt $deadline)
    throw "Timed out waiting for $id."
}

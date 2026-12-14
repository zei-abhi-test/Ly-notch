$pipeName = "notch-ipc"

function Send-NotchActivity {
    param([hashtable]$Payload)
    $client = [System.IO.Pipes.NamedPipeClientStream]::new(".", $pipeName, [System.IO.Pipes.PipeDirection]::Out)
    $client.Connect(2000)
    $writer = [System.IO.StreamWriter]::new($client, [System.Text.UTF8Encoding]::new($false))
    $writer.WriteLine(($Payload | ConvertTo-Json -Compress))
    $writer.Flush()
    $writer.Dispose()
    $client.Dispose()
}

for ($i = 1; $i -le 5; $i++) {
    Send-NotchActivity @{
        id       = "ps-demo-job"
        app      = "PowerShell"
        title    = "Syncing artifacts"
        subtitle = "Batch $i of 5"
        status   = "running"
        progress = $i / 5.0
        accent   = "#38BDF8"
        ttl_ms   = 5000
    }
    Start-Sleep -Milliseconds 300
}

Send-NotchActivity @{
    id     = "ps-demo-job"
    status = "dismiss"
}

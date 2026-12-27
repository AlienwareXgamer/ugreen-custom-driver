// Track B KMDF + ACX + BthPort L2CAP Driver for UGREEN Studio Max5s (HP208)
// Compile strictly with /kernel /EHs-c- /GR- in WDK (Isolated Dev VHDX Only).
// All pool allocations strictly use POOL_FLAG_NON_PAGED (NX, zero RWX).

#include <ntddk.h>
#include <wdf.h>
#include <acx.h>
#include <bthdef.h>
#include <bthddi.h>
#include "../include/avdtp_ldac.h"

#define MAX5S_POOL_TAG '5xAM'
#define MAX5S_MDL_POOL_DEPTH 16u
#define MAX5S_MDL_BUFFER_BYTES MAX5S_L2CAP_MTU_3DH5

typedef enum _MAX5S_AVDTP_STATE {
    AvdtpIdle = 0,
    AvdtpConfigured,
    AvdtpOpen,
    AvdtpStreaming,
    AvdtpSuspended
} MAX5S_AVDTP_STATE;

typedef struct _MAX5S_DEVICE_CONTEXT {
    WDFDEVICE Device;
    ACXCIRCUIT RenderCircuit;
    WDFIOTARGET BthTarget;
    BTH_ADDR RemoteAddress;
    L2CAP_CHANNEL_HANDLE MediaChannel;
    uint16_t NegotiatedMtu;
    uint8_t AvrcpAbsoluteVolume;
    bool RemoteLdacCapable;
    MAX5S_AVDTP_STATE AvdtpState;
    KSPIN_LOCK Lock;
    PVOID MdlBackingPool;
    PMDL MdlRing[MAX5S_MDL_POOL_DEPTH];
    BRB ServerRegisterBrb;
} MAX5S_DEVICE_CONTEXT, *PMAX5S_DEVICE_CONTEXT;

WDF_DECLARE_CONTEXT_TYPE_WITH_NAME(MAX5S_DEVICE_CONTEXT, Max5sGetDeviceContext)

EVT_WDF_DRIVER_DEVICE_ADD Max5sEvtDeviceAdd;
EVT_WDF_DEVICE_PREPARE_HARDWARE Max5sEvtPrepareHardware;
EVT_WDF_DEVICE_RELEASE_HARDWARE Max5sEvtReleaseHardware;

// DISPATCH_LEVEL-safe BthPort L2CAP indication callback (non-blocking)
VOID Max5sL2capIndicationCallback(
    _In_ PVOID Context,
    _In_ INDICATION_CODE Indication,
    _In_ PINDICATION_PARAMETERS Parameters
) {
    PMAX5S_DEVICE_CONTEXT ctx = (PMAX5S_DEVICE_CONTEXT)Context;
    if (!ctx) {
        return;
    }

    KIRQL oldIrql;
    KeAcquireSpinLock(&ctx->Lock, &oldIrql);
    switch (Indication) {
        case IndicationRemoteConnect:
            ctx->AvdtpState = AvdtpOpen;
            break;
        case IndicationRemoteDisconnect:
            ctx->AvdtpState = AvdtpIdle;
            ctx->MediaChannel = nullptr;
            break;
        case IndicationRemoteConfigRequest:
            ctx->NegotiatedMtu = max5s_select_l2cap_mtu(
                Parameters->Parameters.ConfigRequest.Out.Mtu >= MAX5S_L2CAP_MTU_3DH5
            );
            break;
        default:
            break;
    }
    KeReleaseSpinLock(&ctx->Lock, oldIrql);
}

static NTSTATUS Max5sAllocateMdlPool(_Inout_ PMAX5S_DEVICE_CONTEXT ctx) {
    const SIZE_T totalBytes = MAX5S_MDL_POOL_DEPTH * MAX5S_MDL_BUFFER_BYTES;
    ctx->MdlBackingPool = ExAllocatePool2(
        POOL_FLAG_NON_PAGED,
        totalBytes,
        MAX5S_POOL_TAG
    );
    if (!ctx->MdlBackingPool) {
        return STATUS_INSUFFICIENT_RESOURCES;
    }

    for (ULONG i = 0; i < MAX5S_MDL_POOL_DEPTH; ++i) {
        PUCHAR slice = static_cast<PUCHAR>(ctx->MdlBackingPool) + (i * MAX5S_MDL_BUFFER_BYTES);
        ctx->MdlRing[i] = IoAllocateMdl(slice, MAX5S_MDL_BUFFER_BYTES, FALSE, FALSE, nullptr);
        if (!ctx->MdlRing[i]) {
            return STATUS_INSUFFICIENT_RESOURCES;
        }
        MmBuildMdlForNonPagedPool(ctx->MdlRing[i]);
    }
    return STATUS_SUCCESS;
}

static VOID Max5sFreeMdlPool(_Inout_ PMAX5S_DEVICE_CONTEXT ctx) {
    for (ULONG i = 0; i < MAX5S_MDL_POOL_DEPTH; ++i) {
        if (ctx->MdlRing[i]) {
            IoFreeMdl(ctx->MdlRing[i]);
            ctx->MdlRing[i] = nullptr;
        }
    }
    if (ctx->MdlBackingPool) {
        ExFreePoolWithTag(ctx->MdlBackingPool, MAX5S_POOL_TAG);
        ctx->MdlBackingPool = nullptr;
    }
}

static NTSTATUS Max5sSendBrbSync(_In_ WDFIOTARGET target, _Inout_ PBRB brb) {
    WDF_MEMORY_DESCRIPTOR memDesc;
    WDF_MEMORY_DESCRIPTOR_INIT_BUFFER(&memDesc, brb, brb->BrbHeader.Length);
    return WdfIoTargetSendInternalIoctlSynchronously(
        target,
        nullptr,
        IOCTL_INTERNAL_BTH_SUBMIT_BRB,
        &memDesc,
        nullptr,
        nullptr,
        nullptr
    );
}

static NTSTATUS Max5sHandleKsStreamState(
    _Inout_ PMAX5S_DEVICE_CONTEXT ctx,
    _In_ KSSTATE ksState
) {
    if (!ctx->RemoteLdacCapable) {
        // Notify user-mode controller that HP208 SEP lacks LDAC until enabled over SPP/BLE
        return STATUS_DEVICE_NOT_READY;
    }
    switch (ksState) {
        case KSSTATE_ACQUIRE:
            ctx->AvdtpState = AvdtpOpen;
            break;
        case KSSTATE_RUN:
            ctx->AvdtpState = AvdtpStreaming;
            break;
        case KSSTATE_PAUSE:
            ctx->AvdtpState = AvdtpSuspended;
            break;
        case KSSTATE_STOP:
        default:
            ctx->AvdtpState = AvdtpConfigured;
            break;
    }
    return STATUS_SUCCESS;
}

NTSTATUS Max5sEvtPrepareHardware(
    _In_ WDFDEVICE Device,
    _In_ WDFCMRESLIST ResourcesRaw,
    _In_ WDFCMRESLIST ResourcesTranslated
) {
    UNREFERENCED_PARAMETER(ResourcesRaw);
    UNREFERENCED_PARAMETER(ResourcesTranslated);

    PMAX5S_DEVICE_CONTEXT ctx = Max5sGetDeviceContext(Device);
    NTSTATUS status = Max5sAllocateMdlPool(ctx);
    if (!NT_SUCCESS(status)) {
        Max5sFreeMdlPool(ctx);
        return status;
    }

    ctx->BthTarget = WdfDeviceGetIoTarget(Device);
    RtlZeroMemory(&ctx->ServerRegisterBrb, sizeof(ctx->ServerRegisterBrb));
    ctx->ServerRegisterBrb.BrbHeader.Type = BRB_L2CA_REGISTER_SERVER;
    ctx->ServerRegisterBrb.BrbHeader.Length = sizeof(BRB_L2CA_REGISTER_SERVER);
    ctx->ServerRegisterBrb.BrbL2caRegisterServer.Psm = MAX5S_AVDTP_PSM;
    ctx->ServerRegisterBrb.BrbL2caRegisterServer.IndicationCallback = Max5sL2capIndicationCallback;
    ctx->ServerRegisterBrb.BrbL2caRegisterServer.IndicationCallbackContext = ctx;

    return Max5sSendBrbSync(ctx->BthTarget, &ctx->ServerRegisterBrb);
}

NTSTATUS Max5sEvtReleaseHardware(
    _In_ WDFDEVICE Device,
    _In_ WDFCMRESLIST ResourcesTranslated
) {
    UNREFERENCED_PARAMETER(ResourcesTranslated);
    PMAX5S_DEVICE_CONTEXT ctx = Max5sGetDeviceContext(Device);
    Max5sHandleKsStreamState(ctx, KSSTATE_STOP);
    Max5sFreeMdlPool(ctx);
    return STATUS_SUCCESS;
}

NTSTATUS Max5sEvtDeviceAdd(
    _In_ WDFDRIVER Driver,
    _Inout_ PWDFDEVICE_INIT DeviceInit
) {
    UNREFERENCED_PARAMETER(Driver);

    WDF_PNPPOWER_EVENT_CALLBACKS pnpCallbacks;
    WDF_PNPPOWER_EVENT_CALLBACKS_INIT(&pnpCallbacks);
    pnpCallbacks.EvtDevicePrepareHardware = Max5sEvtPrepareHardware;
    pnpCallbacks.EvtDeviceReleaseHardware = Max5sEvtReleaseHardware;
    WdfDeviceInitSetPnpPowerEventCallbacks(DeviceInit, &pnpCallbacks);

    WDF_OBJECT_ATTRIBUTES attrs;
    WDF_OBJECT_ATTRIBUTES_INIT_CONTEXT_TYPE(&attrs, MAX5S_DEVICE_CONTEXT);

    WDFDEVICE device = nullptr;
    NTSTATUS status = WdfDeviceCreate(&DeviceInit, &attrs, &device);
    if (!NT_SUCCESS(status)) {
        return status;
    }

    PMAX5S_DEVICE_CONTEXT ctx = Max5sGetDeviceContext(device);
    ctx->Device = device;
    ctx->NegotiatedMtu = MAX5S_L2CAP_MTU_3DH5;
    ctx->AvrcpAbsoluteVolume = 127u;
    ctx->RemoteLdacCapable = false;
    ctx->AvdtpState = AvdtpIdle;
    KeInitializeSpinLock(&ctx->Lock);

    return STATUS_SUCCESS;
}

extern "C" NTSTATUS DriverEntry(
    _In_ PDRIVER_OBJECT DriverObject,
    _In_ PUNICODE_STRING RegistryPath
) {
    WDF_DRIVER_CONFIG config;
    WDF_DRIVER_CONFIG_INIT(&config, Max5sEvtDeviceAdd);
    return WdfDriverCreate(DriverObject, RegistryPath, WDF_NO_OBJECT_ATTRIBUTES, &config, WDF_NO_HANDLE);
}

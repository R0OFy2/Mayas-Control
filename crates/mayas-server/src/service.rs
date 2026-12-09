//! Serviço do Windows (Windows Server 2016 ou mais novo).
//!
//! `mayas-server service install [--depends-on postgresql-x64-15]` registra o
//! serviço "MayasControl" com início automático e reinício em caso de falha.
//! O Gerenciador de Serviços chama o binário com `service run`.

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use anyhow::Context;
use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use crate::config::Config;

pub const SERVICE_NAME: &str = "MayasControl";
const DISPLAY_NAME: &str = "Mayas Control";
const DESCRIPTION: &str = "Servidor do Mayas Control (API e painel web).";
const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;

pub fn command(args: &[String]) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("run") => service_dispatcher::start(SERVICE_NAME, ffi_service_main)
            .context("este comando é chamado pelo Gerenciador de Serviços, não à mão"),
        Some("install") => install(&args[1..]),
        Some("uninstall") => uninstall(),
        Some("start") => start(),
        Some("stop") => stop(),
        _ => anyhow::bail!(
            "uso: mayas-server service install [--depends-on <serviço>] | uninstall | start | stop"
        ),
    }
}

fn install(args: &[String]) -> anyhow::Result<()> {
    let mut dependencies = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--depends-on" => {
                let name = it
                    .next()
                    .context("--depends-on precisa do nome do serviço")?;
                dependencies.push(windows_service::service::ServiceDependency::Service(
                    OsString::from(name),
                ));
            }
            other => anyhow::bail!("opção desconhecida: {other}"),
        }
    }

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .context("abra o prompt como administrador")?;
    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(DISPLAY_NAME),
        service_type: SERVICE_TYPE,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: std::env::current_exe()?,
        launch_arguments: vec![OsString::from("service"), OsString::from("run")],
        dependencies,
        account_name: None, // LocalSystem
        account_password: None,
    };
    let service = manager
        .create_service(&info, ServiceAccess::CHANGE_CONFIG | ServiceAccess::START)
        .context("falha ao criar o serviço (ele já existe?)")?;
    service.set_description(DESCRIPTION)?;
    service.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(24 * 3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![
            ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(5),
            },
            ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(30),
            },
            ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(120),
            },
        ]),
    })?;
    println!("Serviço {SERVICE_NAME} instalado. Inicie com: mayas-server service start");
    Ok(())
}

fn open(access: ServiceAccess) -> anyhow::Result<windows_service::service::Service> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .context("abra o prompt como administrador")?;
    manager
        .open_service(SERVICE_NAME, access)
        .context("serviço não encontrado; rode `mayas-server service install`")
}

fn uninstall() -> anyhow::Result<()> {
    let service = open(ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE)?;
    if service.query_status()?.current_state != ServiceState::Stopped {
        let _ = service.stop();
    }
    service.delete()?;
    println!("Serviço {SERVICE_NAME} removido.");
    Ok(())
}

fn start() -> anyhow::Result<()> {
    open(ServiceAccess::START)?.start(&[] as &[&OsStr])?;
    println!("Serviço {SERVICE_NAME} iniciado.");
    Ok(())
}

fn stop() -> anyhow::Result<()> {
    open(ServiceAccess::STOP)?.stop()?;
    println!("Serviço {SERVICE_NAME} parado.");
    Ok(())
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_args: Vec<OsString>) {
    if let Err(err) = run_service() {
        tracing::error!(error = %format!("{err:#}"), "o serviço parou com erro");
    }
}

fn run_service() -> anyhow::Result<()> {
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let tx = std::sync::Mutex::new(Some(tx));
    let handler = move |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            if let Some(tx) = tx.lock().ok().and_then(|mut t| t.take()) {
                let _ = tx.send(());
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let status = service_control_handler::register(SERVICE_NAME, handler)?;
    let set = |state: ServiceState, code: u32| {
        status.set_service_status(ServiceStatus {
            service_type: SERVICE_TYPE,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: Duration::from_secs(10),
            process_id: None,
        })
    };

    set(ServiceState::StartPending, 0)?;
    let result = (|| {
        let config = Config::from_env()?;
        let _guard = crate::init_tracing(&config)?;
        let rt = crate::runtime()?;
        set(ServiceState::Running, 0)?;
        rt.block_on(crate::serve(config, async {
            let _ = rx.await;
        }))
    })();
    // Código 1 (ERROR_INVALID_FUNCTION genérico) faz o Windows aplicar as ações de falha.
    set(ServiceState::Stopped, u32::from(result.is_err()))?;
    result
}

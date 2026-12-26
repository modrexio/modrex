mod commands;
mod game_package;
mod games;
#[cfg(target_os = "linux")]
mod linux_frame;
#[cfg(target_os = "linux")]
mod linux_page_surface;
#[cfg(target_os = "linux")]
mod linux_refresh_rate;
#[cfg(target_os = "linux")]
mod linux_webkit;
mod preview_fixtures;

#[cfg(windows)]
mod windows_fullscreen;

use tauri::{Manager, WindowEvent, webview::PageLoadEvent};
use tauri_plugin_deep_link::DeepLinkExt;

fn route_deep_link(app: &tauri::AppHandle, url: &tauri::Url) {
    // The user who clicked a link is waiting on the app, and an nxm link starts its own
    // install, so a link must revoke an update on open before any work.
    app.state::<commands::startup::StartupState>().release(app);
    match url.scheme() {
        "modrex" if url.host_str() == Some("mod") => {
            commands::open_mod::spawn_handle_open_mod_url(app, url)
        }
        "modrex" => commands::nexus_oauth::spawn_handle_oauth_callback(app, url.to_string()),
        _ => commands::nxm::spawn_handle_nxm_url(app, url.to_string()),
    }
}

/// The one registry of the IPC surface: registers the invoke handler and drives the
/// TypeScript bindings export (export_typescript_bindings below).
fn ipc_builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .error_handling(tauri_specta::ErrorHandlingMode::Throw)
        // i64 ids cross the IPC as JS numbers. Every source's real id lives in
        // InstalledMod.remote_id as a string, so it never depends on this cast.
        .dangerously_cast_bigints_to_number()
        .commands(tauri_specta::collect_commands![
            // startup
            commands::startup::report_startup_phase,
            commands::startup::get_startup_phase,
            commands::startup::finish_startup,
            commands::startup::wait_for_startup_gate,
            commands::startup::skip_startup_update,
            // api
            commands::api::list_mods,
            commands::api::get_mod_versions,
            commands::api::get_mod,
            commands::api::list_mod_files,
            commands::api::list_mod_links,
            commands::api::list_categories,
            // nexus
            commands::nexus::nexus_search_mods,
            commands::nexus::nexus_list_tags,
            commands::nexus::nexus_get_mod_detail,
            commands::nexus::nexus_list_mod_files,
            commands::nexus::nexus_installed_mods,
            commands::nexus::nexus_check_installed,
            commands::nexus::identify_dropped_archive,
            commands::nexus_oauth::nexus_oauth_start,
            commands::nexus_oauth::nexus_oauth_signed_in,
            commands::nexus_oauth::nexus_oauth_sign_out,
            commands::nexus_oauth::nexus_account,
            commands::nxm::take_early_nxm_failures,
            commands::nxm::take_early_nxm_reviews,
            commands::open_mod::take_early_open_mod,
            commands::nxm::nexus_install_direct,
            commands::api::list_tags,
            // secrets (OS credential store; not Nexus-specific)
            commands::secrets::secret_store_available,
            // discord
            commands::discord::set_discord_presence_enabled,
            commands::discord::update_discord_presence,
            // settings
            commands::settings::get_settings,
            commands::settings::get_game_settings,
            commands::settings::set_launch_options,
            commands::settings::set_crimeboss_install_mode,
            commands::settings::set_suppress_crash_reporter,
            commands::settings::set_skip_fileopenlog_warning,
            commands::sisr::get_sisr_status,
            commands::sisr::set_auto_launch_sisr,
            commands::settings::dismiss_deps_warning,
            commands::settings::record_successful_install,
            commands::settings::get_analytics_consent,
            commands::settings::set_analytics_consent,
            commands::analytics::track_event,
            commands::analytics::set_analytics_language,
            // mods
            commands::mods::get_installed,
            commands::mods::install_mod,
            commands::mods::install_file,
            commands::mods::check_plugin_installs,
            commands::download::cancel_download,
            commands::mods::install_dropped_file,
            commands::mods::identify_mod_via_nexus_content,
            commands::mods::install_confirmed_loader,
            commands::mods::prepare_archive_entries,
            commands::mods::install_from_zip_entry,
            commands::mods::install_cb_flat_archive,
            commands::mods::install_host_pack,
            commands::mods::discard_staged_archive,
            commands::mods::get_resource_review,
            commands::mods::install_reviewed_resources,
            commands::mods::install_nexus_review_pak,
            commands::mods::cancel_resource_review,
            commands::mods::review_resource_recovery,
            commands::mods::keep_current_resources,
            commands::mods::cancel_resource_recovery,
            commands::mods::open_resource_recovery_folder,
            commands::mods::get_engine_ini_location,
            commands::mods::open_engine_ini,
            commands::mods::pick_engine_ini,
            commands::mods::get_graphics_config_location,
            commands::mods::pick_graphics_config,
            commands::mods::open_graphics_config,
            commands::mods::uninstall_mod,
            commands::mods::list_profiles,
            commands::mods::export_profile_share,
            commands::mods::parse_profile_share,
            commands::mods::preview_profile_share,
            commands::mods::import_profile_share,
            commands::mods::save_profile_share_file,
            commands::mods::open_profile_share_file,
            commands::mods::dismiss_pending_share_member,
            commands::mods::pending_share_member_files,
            commands::mods::choose_pending_share_file,
            commands::mods::install_pending_share_member,
            commands::mods::create_profile,
            commands::mods::rename_profile,
            commands::mods::delete_profile,
            commands::mods::switch_profile,
            commands::mods::enable_mod,
            commands::mods::disable_mod,
            commands::mods::move_crimeboss_mod_target,
            commands::mods::reorder_in_folder,
            commands::mods::move_to_folder,
            commands::mods::reorder_children,
            commands::mods::move_folder,
            commands::mods::create_folder,
            commands::mods::rename_folder,
            commands::mods::delete_folder,
            commands::mods::list_leftover_files,
            commands::mods::delete_leftover_files,
            commands::mods::open_mods_folder,
            commands::mods::list_mod_folders,
            commands::mods::open_mod_folder,
            // loaders (registry-driven) plus the PD2 Diesel 3.0 compatibility probe
            commands::superblt::is_pd2_diesel3,
            commands::loaders::list_loaders,
            commands::sources::list_sources,
            commands::loaders::check_loader,
            commands::loaders::ue4ss_presence,
            commands::loaders::ue4ss_plan,
            commands::loaders::uninstall_ue4ss,
            commands::loaders::install_loader,
            // launchers & system
            commands::launchers::detected_installs,
            commands::launchers::detect_installed_games,
            commands::launchers::configure_game_path,
            commands::launchers::select_game_install,
            commands::launchers::pick_folder,
            commands::launchers::launch_game,
            commands::launchers::launch_without_mods,
            commands::launchers::restore_mods,
            commands::launchers::is_game_running,
            commands::launchers::get_game_launch_status,
            commands::launchers::cancel_pending_game_launch,
            commands::launchers::stop_game,
            commands::launchers::shell_open_external,
            commands::launchers::open_game_folder,
            commands::launchers::open_log_file,
            commands::launchers::open_data_folder,
            commands::launchers::open_app_folder,
            // updater
            commands::updater::app_updates_supported,
            commands::updater::check_for_update,
            commands::updater::set_update_channel,
            commands::settings::get_update_channel,
            commands::updater::download_update,
            commands::updater::install_update,
            commands::updater::install_nightly,
            commands::on_open_update::check_after_startup_gate,
            // thumbnails
            commands::thumbnails::get_thumbnail,
            // mod index
            commands::mod_index::get_index_mod_files,
            commands::mod_index::inspect_movie_resources,
            // news
            commands::news::fetch_news,
            commands::news::refresh_news,
            commands::news::fetch_news_page,
            // storage / data management
            commands::storage::get_storage_usage,
            commands::storage::clear_thumbnail_cache,
            commands::storage::clear_index_cache,
            commands::storage::clear_news_cache,
            commands::settings::reset_app_settings,
            commands::pak_viewer::list_pak_assets,
        ])
}

pub fn run() {
    #[cfg(target_os = "linux")]
    let gpu_frames = linux_webkit::configure_frame_transport();

    std::panic::set_hook(Box::new(|panic_info| {
        log::error!("PANIC: {panic_info}");
    }));

    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("install rustls crypto provider");

    let (discord_state, discord_rx) = commands::discord::DiscordState::new(true);
    let holding = commands::on_open_update::holding_build();

    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            #[cfg(target_os = "linux")]
            if commands::launchers::flatpak::handle_ownership_probe(&argv) {
                return;
            }
            // Not argv itself, it can carry an nxm:// URL with a real download token.
            log::info!("second instance launched with {} arg(s)", argv.len());
            // A second launch is the user asking for the app, so surface the existing window.
            // Until startup shows main, main may still be empty and the splash is the app.
            let presented = app.state::<commands::startup::StartupState>().presented();
            let label = if presented { "main" } else { "splash" };
            if let Some(window) = app.get_webview_window(label) {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }));
    }

    let app = builder
        .manage(commands::updater::UpdaterState::new())
        .manage(commands::mods::StateLocks::default())
        .manage(commands::mods::ResourceLocks::default())
        .manage(commands::mods::ResourceReviews::default())
        .manage(commands::mods::IniLocations::default())
        .manage(commands::mods::GraphicsConfigLocations::default())
        .manage(commands::startup::StartupState::new(holding))
        .manage(commands::on_open_update::OnOpenUpdate::new(holding))
        .manage(discord_state)
        .register_asynchronous_uri_scheme_protocol("thumb", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(commands::thumbnails::handle_thumb_protocol(&app, request));
            });
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(focused) => commands::analytics::window_focus_changed(
                window.app_handle(),
                window.label(),
                *focused,
            ),
            // Closing the splash before main is shown would leave a running app with no
            // window at all. It skips an update on open instead, and the splash stays until
            // startup finishes or its recovery button opens main.
            WindowEvent::CloseRequested { api, .. } if window.label() == "splash" => {
                let startup = window.state::<commands::startup::StartupState>();
                if !startup.presented() {
                    api.prevent_close();
                    startup.release(window.app_handle());
                }
            }
            _ => {}
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Warn)
                .level_for("modrex_lib", log::LevelFilter::Info)
                .max_file_size(5_000_000)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepOne)
                .build(),
        )
        .setup(move |app| {
            log::info!("Modrex started");
            // The one staged-archive registry this application owns. Commands reach it
            // through managed state, so nothing has to consult a process global.
            app.manage(commands::mods::StagingRegistry::new());
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                windows_fullscreen::install(&window)?;
            }
            #[cfg(target_os = "linux")]
            linux_frame::install(app)?;
            // Shared memory frames keep the 60 fps cap, because each one is copied by the CPU.
            #[cfg(target_os = "linux")]
            if gpu_frames {
                linux_refresh_rate::install(app)?;
            }

            // An unmarked Linux release comes from a package that installs its own desktop
            // entry. A handler written here would name this binary's absolute path, which
            // bypasses a Nix wrapper and cannot start a Flatpak from the host.
            #[cfg(desktop)]
            let package_installed = cfg!(all(target_os = "linux", not(debug_assertions)))
                && tauri::utils::platform::bundle_type().is_none();
            #[cfg(desktop)]
            if !package_installed {
                for scheme in ["nxm", "modrex"] {
                    // Linux registration shells out to xdg-mime and update-desktop-database,
                    // which are not on every system. Losing deep links beats refusing to start.
                    if let Err(e) = app.deep_link().register(scheme) {
                        log::warn!("could not register the {scheme} scheme: {e}");
                    }
                }
            }

            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    route_deep_link(&handle, &url);
                }
            });

            // A link that launched this very process isn't replayed through
            // on_open_url on Windows/Linux, it only surfaces via get_current.
            let mut launched_by_link = false;
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                launched_by_link = !urls.is_empty();
                for url in urls {
                    route_deep_link(app.handle(), &url);
                }
            }

            // Started last, after the staging registry the exit handler reads is managed.
            if holding {
                tauri::async_runtime::spawn(commands::on_open_update::run(
                    app.handle().clone(),
                    launched_by_link,
                ));
                tauri::async_runtime::spawn(commands::on_open_update::watchdog(
                    app.handle().clone(),
                ));
            }

            Ok(())
        })
        .on_page_load(|webview, payload| {
            if webview.label() != "splash" || payload.event() != PageLoadEvent::Finished {
                return;
            }
            if webview
                .state::<commands::startup::StartupState>()
                .is_ready()
            {
                return;
            }
            if let Err(error) = webview.window().show() {
                log::error!("failed to show loaded startup window: {error}");
            }
        })
        .invoke_handler(ipc_builder().invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    // The single instance plugin claims its bus name during build, before run creates the windows.
    #[cfg(target_os = "linux")]
    if let Err(error) =
        commands::launchers::flatpak::verify_single_instance(&app.config().identifier)
    {
        use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

        log::error!("{error}");
        // GTK needs its main context to dispatch the dialog while startup is blocked.
        let dialog_loop = glib::MainLoop::new(None, false);
        let dismiss = dialog_loop.clone();
        app.dialog()
            .message(error)
            .kind(MessageDialogKind::Error)
            .show(move |_| {
                glib::idle_add_once(move || dismiss.quit());
            });
        dialog_loop.run();
        app.cleanup_before_exit();
        std::process::exit(1);
    }

    commands::settings::migrate_from_old_identifier(app.handle());
    commands::analytics::start(app.handle());

    let games_configured = commands::settings::read_settings(app.handle())
        .games
        .as_ref()
        .map(|g| g.values().filter(|gs| gs.game_path.is_some()).count())
        .unwrap_or(0);
    commands::analytics::track(
        app.handle(),
        "app_started",
        serde_json::json!({ "games_configured": games_configured }),
    );

    {
        let discord_enabled =
            commands::settings::read_settings(app.handle()).discord_rich_presence_enabled;
        let discord_state = app.state::<commands::discord::DiscordState>();
        discord_state
            .enabled
            .store(discord_enabled, std::sync::atomic::Ordering::Relaxed);
        commands::discord::start(std::sync::Arc::clone(&discord_state.enabled), discord_rx);
    }

    let handle = app.handle().clone();
    tauri::async_runtime::spawn(commands::mod_index::ensure_index(handle));

    let handle = app.handle().clone();
    tauri::async_runtime::spawn(commands::thumbnails::cleanup_thumbnail_cache(handle));

    // A holding build's renderer asks after its startup gate instead, so this check cannot
    // raise the pop-up during an update on open.
    #[cfg(not(debug_assertions))]
    if !holding && commands::updater::supports_app_updates() {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = commands::updater::check_for_update(handle).await {
                log::warn!("startup update check: {e}");
            }
        });
    }

    // Archives still waiting on a prompt when the app exits are removed through the plans
    // the registry holds for them, so a closed window does not leave them behind. Nothing is
    // recovered after a crash: an artifact whose ownership cannot be proven is left alone.
    app.run(move |app_handle, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            commands::mods::discard_all_staged_archives(app_handle);
            commands::mods::discard_all_resource_reviews(app_handle);
            if holding {
                commands::on_open_update::clear_step_mark(app_handle);
            }
        }
    });
}

/// Regenerates src/shared/bindings.ts from the command registry. CI asserts the result
/// matches the committed file. Driven by tests/export_bindings.rs, deliberately an
/// integration test: referencing ipc_builder() links the whole command surface, including
/// rfd's comctl32 v6 dialog imports, which need the manifest build.rs embeds only in tests.
#[doc(hidden)]
pub fn export_game_catalog() {
    games::catalog::export_catalog();
}

#[doc(hidden)]
pub fn export_preview_fixtures() {
    preview_fixtures::export_preview_fixtures();
}

#[doc(hidden)]
pub fn export_typescript_bindings() {
    ipc_builder()
        .export(
            specta_typescript::Typescript::default(),
            "../src/shared/bindings.ts",
        )
        .expect("failed to export typescript bindings");
}

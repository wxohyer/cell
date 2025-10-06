use yew::prelude::*;
use yew_router::prelude::*;

// 定义路由
#[derive(Routable, PartialEq, Eq, Clone, Debug)]
enum Route {
    #[at("/")]
    Home,
    #[at("/about")]
    About,
}

// 首页组件
#[function_component(Home)]
fn home() -> Html {
    html! {
        <div>
            <h1>{ "🏠 Home Page" }</h1>
            <Link<Route> to={Route::About}>{ "Go to About" }</Link<Route>>
        </div>
    }
}

// 关于页组件
#[function_component(About)]
fn about() -> Html {
    html! {
        <div>
            <h1>{ "📘 About Page" }</h1>
            <Link<Route> to={Route::Home}>{ "Back Home" }</Link<Route>>
        </div>
    }
}

// 主应用
#[function_component(App)]
fn app() -> Html {
    html! {
        <BrowserRouter>
            <Switch<Route> render={Callback::from(switch)} />
        </BrowserRouter>
    }
}

fn switch(routes: Route) -> Html {
    match routes {
        Route::Home => html! { <Home /> },
        Route::About => html! { <About /> },
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    yew::Renderer::<App>::new().render();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}

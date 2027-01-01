package com.astrism.remote;

import android.app.Activity;
import android.os.Bundle;
import android.graphics.Color;
import android.net.Uri;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceError;
import android.webkit.WebResourceResponse;
import java.util.Map;
import java.util.HashMap;
import java.util.Collections;
import java.io.InputStream;
import java.io.ByteArrayInputStream;
import android.widget.*;
import java.net.URI;
import java.util.Locale;

/** A dedicated mobile shell for the same desktop-served companion UI. No local Agent or JavaScript bridge. */
public final class MainActivity extends Activity {
    private WebView web;
    private LinearLayout root;
    private URI origin;
    private static final String LOCAL_HOST="appassets.androidplatform.net";
    private String previousAddress = "";
    private int dp(float n) { return (int)(n * getResources().getDisplayMetrics().density + .5f); }

    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        previousAddress = getPreferences(MODE_PRIVATE).getString("address", "");
        connectScreen(null);
    }

    private LinearLayout base() {
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);
        layout.setBackgroundColor(Color.rgb(245,247,252));
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            layout.setOnApplyWindowInsetsListener((view, insets) -> {
                android.graphics.Insets system = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.ime());
                view.setPadding(system.left, system.top, system.right, system.bottom);
                return insets;
            });
        }
        setContentView(layout);
        return layout;
    }

    private void disconnect() {
        if (web != null) {
            web.stopLoading();
            if(web.getParent() instanceof android.view.ViewGroup) ((android.view.ViewGroup)web.getParent()).removeView(web);
            web.destroy(); web = null;
        }
        origin=null;
        connectScreen(null);
    }

    private TextView text(String content, int size) {
        TextView t = new TextView(this); t.setText(content); t.setTextSize(size);
        t.setTextColor(Color.rgb(32,40,59)); return t;
    }

    private void connectScreen(String error) {
        root = base();
        LinearLayout panel = new LinearLayout(this); panel.setOrientation(LinearLayout.VERTICAL);
        panel.setPadding(dp(26),dp(50),dp(26),dp(20)); panel.setGravity(Gravity.CENTER_HORIZONTAL);
        root.addView(panel,new LinearLayout.LayoutParams(-1,-2));
        ImageView icon = new ImageView(this); icon.setImageResource(R.drawable.astrism_icon);
        panel.addView(icon,new LinearLayout.LayoutParams(dp(60),dp(60)));
        TextView title=text("Astrism Remote",26); title.setGravity(Gravity.CENTER);
        panel.addView(title,new LinearLayout.LayoutParams(-1,dp(68)));
        EditText address=new EditText(this); address.setSingleLine(true);
        address.setInputType(android.text.InputType.TYPE_CLASS_TEXT | android.text.InputType.TYPE_TEXT_VARIATION_URI);
        address.setHint("桌面地址或配对链接"); address.setText(previousAddress);
        panel.addView(address,new LinearLayout.LayoutParams(-1,dp(58)));
        Button connect=new Button(this); connect.setText("连接");
        panel.addView(connect,new LinearLayout.LayoutParams(-1,dp(56)));
        TextView message=text(error==null?"":error,13); panel.addView(message);
        connect.setOnClickListener(v->{
            try { open(address.getText().toString().trim()); }
            catch(IllegalArgumentException e) { message.setText(e.getMessage()); }
        });
    }

    private static URI parse(String address) {
        if (!address.contains("://")) address="http://"+address;
        try {
            URI uri=URI.create(address);
            if (!("http".equalsIgnoreCase(uri.getScheme())||"https".equalsIgnoreCase(uri.getScheme()))||
                uri.getHost()==null||uri.getUserInfo()!=null || uri.getQuery()!=null ||
                (uri.getPath()!=null&&!uri.getPath().isEmpty()&&!uri.getPath().equals("/"))) throw new IllegalArgumentException();
            return uri;
        } catch(Exception e) { throw new IllegalArgumentException("请输入桌面端显示的连接地址或配对链接"); }
    }

    private static int port(URI uri) {
        return uri.getPort()!=-1?uri.getPort():("https".equalsIgnoreCase(uri.getScheme())?443:80);
    }

    private boolean sameOrigin(Uri u) {
        try {
            URI uri=URI.create(u.toString());
            return origin!=null&&origin.getScheme().equalsIgnoreCase(uri.getScheme())&&
                origin.getHost().equalsIgnoreCase(uri.getHost())&&port(origin)==port(uri)&&uri.getUserInfo()==null;
        } catch(Exception e) { return false; }
    }

    private void open(String address) {
        URI uri=parse(address); origin=uri;
        boolean encrypted=uri.getRawFragment()!=null&&uri.getRawFragment().startsWith("relay=");
        if(encrypted && !"https".equalsIgnoreCase(uri.getScheme())) throw new IllegalArgumentException("Relay requires HTTPS");
        String target=uri.toASCIIString();
        previousAddress=uri.getScheme().toLowerCase(Locale.ROOT)+"://"+uri.getRawAuthority()+"/";
        getPreferences(MODE_PRIVATE).edit().putString("address",previousAddress).apply();
        if(encrypted){
            // The native app ships the same trusted UI locally. A relay server
            // cannot replace the JavaScript that handles the pairing secret.
            origin=URI.create("https://"+LOCAL_HOST);
            String remoteOrigin=uri.getScheme()+"://"+uri.getRawAuthority();
            if(!uri.getRawFragment().matches("relay=[A-Za-z0-9_-]{43}")) throw new IllegalArgumentException("Invalid relay pairing link");
            target=origin.toString()+"/index.html#"+uri.getRawFragment()+"&origin="+Uri.encode(remoteOrigin);
        }
        root=base();
        LinearLayout bar=new LinearLayout(this);bar.setGravity(Gravity.CENTER_VERTICAL);bar.setPadding(dp(8),0,dp(8),0);
        Button back=new Button(this);back.setText("‹");back.setContentDescription("返回连接");
        back.setOnClickListener(v->disconnect());bar.addView(back,new LinearLayout.LayoutParams(dp(48),dp(44)));
        TextView host=text(uri.getHost(),13);bar.addView(host,new LinearLayout.LayoutParams(0,dp(44),1));
        root.addView(bar,new LinearLayout.LayoutParams(-1,dp(44)));
        web=new WebView(this);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        web.getSettings().setAllowFileAccess(false);
        web.getSettings().setAllowContentAccess(false);
        web.getSettings().setMixedContentMode(android.webkit.WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        web.getSettings().setSupportMultipleWindows(false);
        web.setWebViewClient(new WebViewClient(){
            @Override public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
                if(!encrypted || !LOCAL_HOST.equals(request.getUrl().getHost())) return null;
                String file=request.getUrl().getPath();
                String mime;
                switch(file==null?"":file) {
                    case "/index.html": mime="text/html";break;
                    case "/app.js": case "/relay-transport.js": mime="text/javascript";break;
                    case "/style.css": mime="text/css";break;
                    case "/manifest.webmanifest": mime="application/manifest+json";break;
                    case "/icon.png": mime="image/png";break;
                    default:return new WebResourceResponse("text/plain","UTF-8",404,"Not Found",Collections.emptyMap(),new ByteArrayInputStream(new byte[0]));
                }
                try{
                    InputStream data=getAssets().open("remote"+file);
                    Map<String,String> headers=new HashMap<>();
                    headers.put("Content-Security-Policy","default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src wss: 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'");
                    headers.put("Referrer-Policy","no-referrer");
                    return new WebResourceResponse(mime,"UTF-8",200,"OK",headers,data);
                }catch(java.io.IOException ex){return new WebResourceResponse("text/plain","UTF-8",404,"Not Found",Collections.emptyMap(),new ByteArrayInputStream(new byte[0]));}
            }
            @Override public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return !sameOrigin(request.getUrl());
            }
            @Override public void onReceivedError(WebView view, WebResourceRequest req, WebResourceError err) {
                if(req.isForMainFrame()) {
                    view.post(()->{ if(web==view){disconnect();connectScreen("连接失败："+err.getDescription());} });
                }
            }
        });
        root.addView(web,new LinearLayout.LayoutParams(-1,0,1));
        web.loadUrl(target);
    }

    @Override public void onBackPressed() {
        if(web!=null) disconnect(); else super.onBackPressed();
    }
    @Override protected void onDestroy() { if(web!=null){web.destroy();web=null;}super.onDestroy(); }
}
